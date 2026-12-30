// Writes accept only structured fields and a restricted set of predicates.
use super::*;
use crate::db;
use mongodb::bson::{Document, doc};
use serde_json::Map;

pub(super) const MAX_BATCH: usize = 100;

fn scalar(v: &Value) -> bool {
    v.is_string()
        || v.is_number()
        || v.is_boolean()
        || v.as_object()
            .is_some_and(|o| o.len() == 1 && v["$oid"].is_string())
}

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
        let many = name.ends_with("_many");
        let name = name.strip_suffix("_many").unwrap_or(name);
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
            if many && let Some(items) = in_list(v) {
                ensure!(
                    (1..=MAX_BATCH).contains(&items.len()) && items.iter().all(scalar),
                    "$in 需要 1 到 {MAX_BATCH} 个标量或 MongoDB ObjectId"
                );
            } else {
                ensure!(
                    scalar(v),
                    "filter 只接受标量等值条件或 MongoDB ObjectId，批量工具另支持 $in"
                );
            }
        }
        Ok(change)
    }
    fn sql(&self, p: &Profile, name: &str) -> Result<String> {
        let name = name.strip_suffix("_many").unwrap_or(name);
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
            if let Some(items) = in_list(v) {
                let list = items.iter().map(literal).collect::<Result<Vec<_>>>()?;
                filters.push(format!("{} IN ({})", ident(k), list.join(", ")));
            } else {
                filters.push(format!("{} = {}", ident(k), literal(v)?));
            }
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

fn in_list(value: &Value) -> Option<&[Value]> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    obj.get("$in")?.as_array().map(Vec::as_slice)
}

fn literal(v: &Value) -> Result<String> {
    if v.is_null() {
        Ok("NULL".into())
    } else {
        query::literal(v)
    }
}

// Array items cannot select a different table, schema or connection.
fn changes(name: &str, mut params: Value) -> Result<Vec<Change>> {
    let key = match name {
        "oce_insert_many" => "rows",
        "oce_update_many" if params.get("updates").is_some() => "updates",
        _ => return Ok(vec![Change::parse(name, params)?]),
    };
    let target = params
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("写入参数无效"))?;
    let Some(Value::Array(items)) = target.remove(key) else {
        bail!("{key} 应为数组")
    };
    ensure!(
        (1..=MAX_BATCH).contains(&items.len()),
        "每批 1 到 {MAX_BATCH} 项"
    );
    ensure!(
        target
            .keys()
            .all(|k| matches!(k.as_str(), "table" | "schema")),
        "批量参数不能混用"
    );
    let mut changes = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let mut args = target.clone();
        if key == "rows" {
            args.insert("values".into(), item);
        } else {
            let Value::Object(fields) = item else {
                bail!("updates[{index}] 应为对象")
            };
            ensure!(
                fields
                    .keys()
                    .all(|k| matches!(k.as_str(), "filter" | "values")),
                "updates[{index}] 只接受 filter 和 values"
            );
            args.extend(fields);
        }
        changes.push(
            Change::parse(name, Value::Object(args))
                .map_err(|e| anyhow::anyhow!("{key}[{index}]：{e}"))?,
        );
    }
    Ok(changes)
}

enum Command {
    Sql(String),
    Insert(Vec<Document>),
    Update(Document, Document),
    Delete(Document),
}

impl Command {
    // Compile the entire request before sending any part of it to the database.
    fn prepare(p: &Profile, name: &str, changes: Vec<Change>) -> Result<Vec<Self>> {
        if p.engine == MongoDB {
            let bson = |fields| {
                Document::try_from(fields).map_err(|_| anyhow::anyhow!("MongoDB 字段值无效"))
            };
            if matches!(name, "oce_insert" | "oce_insert_many") {
                let docs = changes
                    .into_iter()
                    .map(|c| bson(c.values))
                    .collect::<Result<_>>()?;
                return Ok(vec![Self::Insert(docs)]);
            }
            return changes
                .into_iter()
                .map(|c| {
                    let filter = bson(c.filter)?;
                    if matches!(name, "oce_delete" | "oce_delete_many") {
                        Ok(Self::Delete(filter))
                    } else {
                        Ok(Self::Update(filter, bson(c.values)?))
                    }
                })
                .collect();
        }
        // TDengine DELETE requires a contiguous time range. Never widen a list
        // of timestamps to a range that would include unselected readings.
        if name == "oce_delete_many" && p.engine == TDengine {
            let mut change = changes.into_iter().next().unwrap();
            if let Some((field, items)) = change
                .filter
                .iter()
                .find_map(|(k, v)| in_list(v).map(|items| (k, items)))
            {
                ensure!(
                    change.filter.len() == 1,
                    "TDengine 按列表删除时只接受时间戳字段"
                );
                let field = field.clone();
                let items = items.to_vec();
                return items
                    .into_iter()
                    .map(|item| {
                        change.filter.insert(field.clone(), item);
                        change.sql(p, name).map(Self::Sql)
                    })
                    .collect();
            }
            return Ok(vec![Self::Sql(change.sql(p, name)?)]);
        }
        if name == "oce_insert_many" {
            let first = &changes[0];
            let mut sql = first.sql(p, name)?;
            for row in &changes[1..] {
                ensure!(
                    row.values.len() == first.values.len()
                        && first.values.keys().all(|k| row.values.contains_key(k)),
                    "SQL 批量新增的字段必须一致"
                );
                let values = first
                    .values
                    .keys()
                    .map(|k| literal(&row.values[k]))
                    .collect::<Result<Vec<_>>>()?;
                sql.push_str(if p.engine == TDengine { " (" } else { ", (" });
                sql.push_str(&values.join(", "));
                sql.push(')');
            }
            return Ok(vec![Self::Sql(sql)]);
        }
        changes
            .iter()
            .map(|c| c.sql(p, name).map(Self::Sql))
            .collect()
    }

    async fn execute(
        self,
        client: &query::Client,
        p: &Profile,
        table: &str,
        many: bool,
    ) -> Result<Value> {
        use query::Client;
        if let Client::Mongo(c) = client {
            let collection = c.database(&p.db).collection::<Document>(table);
            return Ok(match self {
                Self::Insert(rows) if many => {
                    let r = collection.insert_many(rows).ordered(true).await?;
                    json!({"affected":r.inserted_ids.len()})
                }
                Self::Insert(mut rows) => {
                    collection.insert_one(rows.remove(0)).await?;
                    json!({"affected":1})
                }
                Self::Update(filter, values) => {
                    let update = doc! {"$set":values};
                    let r = if many {
                        collection.update_many(filter, update).await?
                    } else {
                        collection.update_one(filter, update).await?
                    };
                    json!({"matched":r.matched_count,"affected":r.modified_count})
                }
                Self::Delete(filter) => {
                    let r = if many {
                        collection.delete_many(filter).await?
                    } else {
                        collection.delete_one(filter).await?
                    };
                    json!({"affected":r.deleted_count})
                }
                Self::Sql(_) => bail!("错误的写入类型"),
            });
        }
        let Self::Sql(sql) = self else {
            bail!("错误的写入类型")
        };
        if let Client::Pg(c, _) = client {
            return Ok(json!({"affected":c.execute(sql.as_str(), &[]).await?}));
        }
        if let Client::Ws(ws) = client {
            use taos::AsyncQueryable;
            return Ok(json!({"affected":ws.exec(sql).await?}));
        }
        let grid = client.execute_sql(p, &sql).await?;
        if many
            && p.engine == TDengine
            && grid
                .cols
                .first()
                .is_some_and(|c| c.eq_ignore_ascii_case("affected_rows"))
            && let Some(affected) = grid
                .rows
                .first()
                .and_then(|r| r.first())
                .and_then(Option::as_deref)
                .and_then(|n| n.parse::<u64>().ok())
        {
            return Ok(json!({"affected":affected}));
        }
        Ok(json!({"submitted":true}))
    }
}

const UNCONFIRMED: &str = "写入未确认。请核实数据、数据库权限及版本支持，避免重复提交";

fn write_error(error: &anyhow::Error, total: usize) -> anyhow::Error {
    use mongodb::error::{Error, ErrorKind};
    // Ordered insert_many stops at the first rejected document.
    if let Some(e) = error.downcast_ref::<Error>()
        && let ErrorKind::InsertMany(details) = e.kind.as_ref()
        && details.write_concern_error.is_none()
        && let Some(first) = details.write_errors.as_ref().and_then(|v| v.first())
        && first.index < total
    {
        return anyhow::anyhow!(
            "{}",
            json!({"error":"MongoDB 批量插入中止","affected":first.index,
            "failed_index":first.index,"skipped":total-first.index-1})
        );
    }
    anyhow::anyhow!(UNCONFIRMED)
}

impl Worker {
    pub(super) async fn write(&mut self, name: &str, params: Value) -> Result<Value> {
        self.policy.check(name)?;
        let updates = name == "oce_update_many" && params.get("updates").is_some();
        let mut changes = changes(name, params)?;
        let input_count = changes.len();
        let table = changes[0].table.clone();
        let mut schema = changes[0].schema.clone();
        self.resolve(&mut schema, &table)?;
        for change in &mut changes {
            change.schema.clone_from(&schema);
        }
        let p = &self.p;
        let commands = Command::prepare(p, name, changes)?;
        let total = commands.len();
        let sequential = updates || total > 1;
        // Keep the writable PG session local to this request, separate from the read cache.
        let pg;
        let client = if p.engine == Postgres {
            let (c, g) = db::pg_connect(p, false)
                .await
                .map_err(|_| anyhow::anyhow!("无法连接可写节点"))?;
            pg = query::Client::Pg(c, g);
            &pg
        } else {
            query::Client::get(p, &mut self.driver)
                .await
                .map_err(|_| anyhow::anyhow!("无法建立数据库连接"))?
        };
        self.fields = Default::default();
        let mut results = Vec::new();
        for (index, command) in commands.into_iter().enumerate() {
            let result = match self.policy.check(name) {
                Ok(()) => command
                    .execute(client, p, &table, name.ends_with("_many"))
                    .await
                    .map_err(|e| write_error(&e, input_count)),
                Err(e) => Err(e),
            };
            match result {
                Ok(value) if sequential => results.push(value),
                Ok(value) => return Ok(value),
                Err(e) => {
                    self.driver = None;
                    if sequential {
                        bail!(
                            "{}",
                            json!({"error":e.to_string(),"results":results,"failed_index":index,"skipped":total-index-1})
                        )
                    }
                    return Err(e);
                }
            }
        }
        let mut summary = json!({});
        if let Some(affected) = results
            .iter()
            .try_fold(0u64, |n, v| n.checked_add(v["affected"].as_u64()?))
        {
            summary["affected"] = json!(affected);
        }
        summary["results"] = Value::Array(results);
        Ok(summary)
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
        many_tests::check_live_batch(&mut w, table).await?;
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
        assert_eq!(w.run(q.clone()).await?["rows"], json!([]));
        let inserted = w
            .dispatch(
                json!({"name":"oce_insert_many","arguments":{"table":"readings",
            "rows":[{"ts":ts,"val":1},{"val":2,"ts":ts+1},{"ts":ts+2,"val":3}]}}),
            )
            .await?;
        assert_eq!(inserted["affected"], 3);
        assert_eq!(w.run(q.clone()).await?["rows"].as_array().unwrap().len(), 3);
        w.dispatch(json!({"name":"oce_delete_many","arguments":{"table":"readings","filter":{"ts":{"$in":[ts,ts+2]}}}})).await?;
        assert_eq!(w.run(q.clone()).await?["rows"], json!([["2"]]));
        w.dispatch(
            json!({"name":"oce_delete_many","arguments":{"table":"readings","filter":{"ts":ts+1}}}),
        )
        .await?;
        assert_eq!(w.run(q).await?["rows"], json!([]));
    }
    Ok(())
}

#[cfg(test)]
mod many_tests;
