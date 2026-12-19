// Writes never accept free-form SQL or MongoDB operators.
use super::*;
use crate::db;
use mongodb::bson::{Document, doc};
use serde_json::Map;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    table: String,
    #[serde(default)]
    schema: String,
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default)]
    filter: Map<String, Value>,
}
impl Change {
    fn parse(name: &str, params: Value) -> Result<Self> {
        ensure!(
            matches!(name, "oce_insert" | "oce_update" | "oce_delete"),
            "未知写入操作"
        );
        ensure!(
            (name == "oce_insert") == params.get("filter").is_none(),
            "更新和删除需要 filter，新增不接受 filter"
        );
        ensure!(
            (name == "oce_delete") == params.get("values").is_none(),
            "新增和更新需要 values，删除不接受 values"
        );
        let change: Self =
            serde_json::from_value(params).map_err(|_| anyhow::anyhow!("写入参数无效"))?;
        ensure!(
            name == "oce_delete" || !change.values.is_empty(),
            "values 不能为空"
        );
        ensure!(
            name == "oce_insert" || !change.filter.is_empty(),
            "禁止无条件更新或删除"
        );
        ensure!(
            query::valid(&change.table)
                && change
                    .values
                    .keys()
                    .chain(change.filter.keys())
                    .all(|k| query::valid(k)),
            "表名或字段名无效"
        );
        for v in change.filter.values() {
            ensure!(
                v.is_string()
                    || v.is_number()
                    || v.is_boolean()
                    || v.as_object()
                        .is_some_and(|o| o.len() == 1 && v["$oid"].is_string()),
                "filter 只接受非空标量等值条件或 MongoDB ObjectId"
            );
        }
        Ok(change)
    }
    fn sql(&self, p: &Profile, name: &str) -> Result<String> {
        let ident = |s: &str| {
            if p.engine == Postgres {
                format!("\"{s}\"")
            } else {
                format!("`{s}`")
            }
        };
        let table = ident(&self.table);
        let target = if p.engine == Postgres {
            ensure!(query::valid(&self.schema), "无效 schema");
            format!("{}.{table}", ident(&self.schema))
        } else {
            table
        };
        let literal = |v: &Value| match v {
            Value::Null => Ok("NULL".to_string()),
            _ => query::literal(v),
        };
        let mut columns = vec![];
        let mut values = vec![];
        for (key, value) in &self.values {
            columns.push(ident(key));
            values.push(literal(value)?);
        }
        if name == "oce_insert" {
            return Ok(format!(
                "INSERT INTO {target} ({}) VALUES ({})",
                columns.join(", "),
                values.join(", ")
            ));
        }
        let mut filters = vec![];
        for (k, v) in &self.filter {
            filters.push(format!("{} = {}", ident(k), literal(v)?));
        }
        let predicate = filters.join(" AND ");
        let ch = p.engine == ClickHouse;
        let action = if name == "oce_delete" {
            if ch {
                format!("ALTER TABLE {target} DELETE")
            } else {
                format!("DELETE FROM {target}")
            }
        } else {
            let assignments = columns
                .iter()
                .zip(values)
                .map(|(c, v)| format!("{c} = {v}"))
                .collect::<Vec<_>>()
                .join(", ");
            if ch {
                format!("ALTER TABLE {target} UPDATE {assignments}")
            } else {
                format!("UPDATE {target} SET {assignments}")
            }
        };
        Ok(format!("{action} WHERE {predicate}"))
    }
}

impl Worker {
    pub(super) async fn write(&mut self, name: &str, params: Value) -> Result<Value> {
        self.policy.check(name)?;
        let mut change = Change::parse(name, params)?;
        self.resolve(&mut change.schema, &change.table)?;
        let p = &self.p;
        let sql = if p.engine == MongoDB {
            None
        } else {
            Some(change.sql(p, name)?)
        };
        let failed =
            || anyhow::anyhow!("写入未确认。请核实数据、数据库权限及版本支持，避免重复提交");
        // Use a separate session so a writable connection never enters the PG read cache.
        if p.engine == Postgres {
            let (client, _guard) = db::pg_connect(p, false)
                .await
                .map_err(|_| anyhow::anyhow!("无法连接可写节点"))?;
            self.policy.check(name)?;
            let n = client
                .execute(sql.unwrap().as_str(), &[])
                .await
                .map_err(|_| failed())?;
            return Ok(json!({"affected":n}));
        }
        let client = query::Client::get(p, &mut self.driver)
            .await
            .map_err(|_| anyhow::anyhow!("无法建立数据库连接"))?;
        self.policy.check(name)?;
        let result = async {
            if let query::Client::Mongo(c) = client {
                let collection = c.database(&p.db).collection::<Document>(&change.table);
                let values = Document::try_from(change.values)?;
                let filter = Document::try_from(change.filter)?;
                return Ok::<_, anyhow::Error>(match name {
                    "oce_insert" => {
                        collection.insert_one(values).await?;
                        json!({"affected":1})
                    }
                    "oce_update" => {
                        let r = collection.update_one(filter, doc! {"$set":values}).await?;
                        json!({"matched":r.matched_count,"affected":r.modified_count})
                    }
                    "oce_delete" => {
                        json!({"affected":collection.delete_one(filter).await?.deleted_count})
                    }
                    _ => bail!("未知操作"),
                });
            }
            if let query::Client::Ws(ws) = client {
                use taos::AsyncQueryable;
                let affected = ws.exec(sql.unwrap()).await?;
                return Ok(json!({"affected":affected}));
            }
            client.execute_sql(p, &sql.unwrap()).await?;
            Ok(json!({"submitted":true}))
        }
        .await;
        match result {
            Err(_) => {
                self.driver = None;
                Err(failed())
            }
            Ok(v) => {
                self.fields = Default::default();
                Ok(v)
            }
        }
    }
}

#[test]
fn scoped_writes_only() {
    for bad in [
        json!({"table":"t","filter":{}}),
        json!({"table":"t","filter":{"id":null}}),
        json!({"table":"t","filter":{"$where":"x"}}),
        json!({"table":"t","filter":{"id":{"$ne":1}}}),
        json!({"table":"t","filter":{"id":1},"sql":"x"}),
        json!({"table":"t","filter":{"id":1},"values":{}}),
    ] {
        assert!(Change::parse("oce_delete", bad).is_err());
    }
    let p = Postgres.new_profile();
    let update = Change::parse(
        "oce_update",
        json!({"schema":"public","table":"t","values":{"x":2},"filter":{"id":1}}),
    )
    .unwrap();
    assert_eq!(
        update.sql(&p, "oce_update").unwrap(),
        r#"UPDATE "public"."t" SET "x" = 2 WHERE "id" = 1"#
    );
    let bad = Change::parse(
        "oce_insert",
        json!({"schema":"public","table":"t","values":{"x":"a'); DELETE FROM t; --"}}),
    )
    .unwrap();
    assert!(bad.sql(&p, "oce_insert").is_err());
}

// Only tests/live.sh creates these disposable, password-protected loopback fixtures.
#[tokio::test]
#[ignore]
async fn live_writes() -> Result<()> {
    let token = std::env::var("OCE_FIXTURE_TOKEN")?;
    ensure!(
        token.len() == 32 && token.chars().all(|c| c.is_ascii_hexdigit()),
        "fixture token"
    );
    for (engine, key, db_name, schema) in [
        (Postgres, "PG", "postgres", "public"),
        (MongoDB, "MG", "app", ""),
        (ClickHouse, "CH", "default", "default"),
    ] {
        let mut p = engine.new_profile();
        p.host = "127.0.0.1".into();
        p.port = std::env::var(key)?.parse()?;
        p.password = token.clone();
        p.db = db_name.into();
        let table = "oce_permissions_fixture";
        if engine == MongoDB {
            p.user = "demo".into();
        } else {
            let ddl = if engine == Postgres {
                "CREATE TABLE oce_permissions_fixture (id integer, val integer)"
            } else {
                "CREATE TABLE oce_permissions_fixture (id Int32, val Int32) ENGINE = MergeTree ORDER BY id"
            };
            db::execute(p.clone(), ddl.into(), String::new(), db::Request::Query).await?;
        }
        let mut w = Worker {
            p,
            objects: vec![(schema.into(), table.into())],
            policy: Policy::for_tests(Permissions::default()),
            driver: None,
            fields: Default::default(),
        };
        let add =
            json!({"name":"oce_insert","arguments":{"table":table,"values":{"id":7,"val":1}}});
        assert!(w.dispatch(add.clone()).await.is_err());
        w.policy = Policy::for_tests(Permissions {
            insert: true,
            update: true,
            delete: true,
            ..Default::default()
        });
        for (operation, expected) in [
            (add, Some("1")),
            (
                json!({"name":"oce_update","arguments":{"table":table,"filter":{"id":7},"values":{"val":2}}}),
                Some("2"),
            ),
            (
                json!({"name":"oce_delete","arguments":{"table":table,"filter":{"id":7}}}),
                None,
            ),
        ] {
            println!("fixture {engine:?} {}", operation["name"]);
            w.dispatch(operation).await?;
            // ClickHouse mutations can finish after acknowledgement.
            let mut attempts = 0;
            loop {
                let rows = w.run(json!({"table":table,"fields":["val"]})).await?;
                let received = if engine == MongoDB {
                    rows["documents"][0]["val"].as_i64().map(|x| x.to_string())
                } else {
                    rows["rows"][0][0].as_str().map(str::to_owned)
                };
                if received.as_deref() == expected {
                    break;
                }
                attempts += 1;
                ensure!(
                    engine == ClickHouse && attempts < 50,
                    "unexpected result {rows}"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "isolated TDengine container via tests/live.sh"]
async fn live_td_writes() -> Result<()> {
    let mut p = TDengine.new_profile();
    p.host = "127.0.0.1".into();
    p.port = std::env::var("TD2")?.parse()?;
    p.password = std::env::var("TD_PASS")?;
    let client = db::http_client(&p)?;
    db::http_read(&client, &p, "CREATE DATABASE oce_mcp", false).await?;
    p.db = "oce_mcp".into();
    db::http_read(
        &client,
        &p,
        "CREATE TABLE readings (ts TIMESTAMP, val INT)",
        false,
    )
    .await?;
    for ws in [false, true] {
        p.ws = ws;
        let mut w = Worker {
            p: p.clone(),
            objects: vec![(String::new(), "readings".into())],
            policy: Policy::for_tests(Permissions {
                insert: true,
                delete: true,
                ..Default::default()
            }),
            driver: None,
            fields: Default::default(),
        };
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64;
        println!("TDengine fixture ws={ws}");
        w.dispatch(json!({"name":"oce_insert","arguments":{"table":"readings","values":{"ts":ts,"val":1}}})).await?;
        let q = json!({"table":"readings","fields":["val"]});
        assert_eq!(w.run(q.clone()).await?["rows"][0][0], "1");
        w.dispatch(
            json!({"name":"oce_delete","arguments":{"table":"readings","filter":{"ts":ts}}}),
        )
        .await?;
        assert_eq!(w.run(q).await?["rows"], json!([]));
    }
    Ok(())
}
