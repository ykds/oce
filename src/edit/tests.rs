use super::*;
#[test]
fn draft_roundtrip() {
    let mut grid = Grid::default();
    grid.rows.push(vec![Some("1".into()), None]);
    let mut e = Edit::default();
    e.stage(&grid, 0, 1, Some("".into()));
    assert_eq!(grid.rows[0][1], None);
    assert_eq!(e.rows.len(), 1);
    e.stage(&grid, 0, 1, None);
    assert!(e.rows.is_empty());
}
#[test]
fn mongo_numbers_are_lossless() {
    let old = serde_json::json!({"$numberLong":"1713348379132605358"});
    assert_eq!(
        mongo::convert(&old, "1713348379132605359").unwrap()["$numberLong"],
        "1713348379132605359"
    );
    assert!(mongo::convert(&old, "1.4").is_err());
    assert!(mongo::convert(&serde_json::json!(true), "no").is_err());
}
#[test]
fn choose_only_direct_table() {
    assert_eq!(
        write::ch_table("SELECT *\nFROM `samples` WHERE id=2 ORDER BY id LIMIT 5").as_deref(),
        Some("samples")
    );
    for q in [
        "select * from t join t2 using id",
        "select * from a,b",
        "select * from a.b",
        "select * from a union all select * from b",
        "select 1 as id from a",
    ] {
        assert!(write::ch_table(q).is_none(), "{q}");
    }
}
#[tokio::test]
#[ignore = "only isolated disposable local OCE databases"]
async fn live_result_edit() -> Result<()> {
    use mongodb::bson::{Document, doc};
    let name = format!("oce_edit_{}", std::process::id());
    for engine in [Postgres, MongoDB, ClickHouse] {
        let mut p = engine.new_profile();
        p.host = "127.0.0.1".into();
        p.port = match engine {
            Postgres => 15432,
            ClickHouse => 18123,
            _ => 37017,
        };
        p.db = "oce_test".into();
        p.user = "oce".into();
        p.password = std::env::var("OCE_FIXTURE_TOKEN")?;
        let query = |sql: String| db::execute(p.clone(), sql, name.clone(), db::Request::Query);
        let mut collection = None;
        if engine == MongoDB {
            let c = db::mongo_client(&p)?
                .database(&p.db)
                .collection::<Document>(&name);
            c.insert_one(doc! {"name":"old","seq":9007199254740993i64,"remove":true})
                .await?;
            collection = Some(c);
        } else {
            query(if engine==Postgres{format!("CREATE TABLE {name} (id INT PRIMARY KEY,name TEXT,amount NUMERIC(14,2))")}else{format!("CREATE TABLE {name} (id UInt64,name String,amount Decimal(14,2)) ENGINE=MergeTree ORDER BY id")}).await?;
        }
        let check = async {
            if engine != MongoDB {
                query(format!(
                    "INSERT INTO {name} VALUES(1,'old',1.25),(2,'keep',2.50)"
                ))
                .await?;
            }
            let read = || {
                query(if engine == MongoDB {
                    "{}".into()
                } else {
                    format!("SELECT * FROM {name} ORDER BY id")
                })
            };
            let g = read().await?;
            let target = g.target.context("missing target")?;
            let mut new = g.rows[0].clone();
            let text = "中文 O'Neil \\ 42";
            if engine == MongoDB {
                let mut doc = mongo::original(&new)?;
                doc["name"] = serde_json::json!(text);
                doc["added"] = serde_json::json!(false);
                doc.as_object_mut().unwrap().remove("remove");
                new[0] = Some(doc.to_string());
            } else {
                new[1] = Some(text.to_owned());
                new[2] = Some("77.25".into());
            }
            let mut batch = write::Batch {
                target,
                cols: g.cols,
                changes: vec![(0, g.rows[0].clone(), Some(new.clone()))],
            };
            let mut done = 0;
            batch.apply(&p, &mut done).await?;
            ensure!(
                done == 1 && read().await?.rows[0] == new,
                "write check failed"
            );
            done = 0;
            ensure!(
                batch.apply(&p, &mut done).await.is_err() && done == 0,
                "stale update accepted"
            );
            if engine == Postgres {
                let mut next = new.clone();
                next[1] = Some("rollback".into());
                batch.changes.insert(0, (0, new.clone(), Some(next)));
                ensure!(
                    batch.apply(&p, &mut done).await.is_err() && read().await?.rows[0] == new,
                    "rollback failed"
                );
            }
            if engine == ClickHouse {
                query(format!("INSERT INTO {name} VALUES(1,'old',1.25)")).await?;
                ensure!(
                    batch.apply(&p, &mut done).await.is_err(),
                    "duplicate key accepted"
                );
            }
            batch.changes = vec![(0, g.rows[0].clone(), None)];
            ensure!(
                batch.apply(&p, &mut done).await.is_err(),
                "stale deletion accepted"
            );
            batch.changes = vec![(0, new, None)];
            if engine == ClickHouse {
                ensure!(
                    batch.apply(&p, &mut done).await.is_err(),
                    "duplicate deletion accepted"
                );
                batch.changes = vec![(1, g.rows[1].clone(), None)];
                batch.apply(&p, &mut done).await?;
                ensure!(
                    done == 1
                        && read()
                            .await?
                            .rows
                            .iter()
                            .all(|r| r[0].as_deref() == Some("1")),
                    "wrong ClickHouse deletion"
                );
            } else {
                batch.apply(&p, &mut done).await?;
                ensure!(
                    done == 1 && read().await?.rows == g.rows[1..],
                    "wrong deletion"
                );
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if let Some(c) = collection {
            c.drop().await?
        } else {
            query(format!("DROP TABLE {name}")).await?;
        }
        check.with_context(|| format!("{engine:?} result editing"))?;
        println!("{engine:?} passed");
    }
    Ok(())
}

#[test]
fn delete_draft_is_reversible_and_requires_identity() {
    let mut g = Grid::default();
    g.rows.push(vec![Some("1".into()), None]);
    let mut e = Edit::default();
    e.delete(&g, Postgres, 0);
    assert!(!e.dirty());
    g.target = Some(write::Target {
        keys: vec![0],
        table: "t".into(),
        ..Default::default()
    });
    e.delete(&g, TDengine, 0);
    assert!(!e.dirty());
    e.delete(&g, Postgres, 0);
    assert!(e.dirty() && e.deleted(0));
    e.set_null(&g, 0, 1);
    assert!(e.deleted(0));
    e.undo(&g, 0);
    assert!(!e.dirty());
    g.rows[0][0] = None;
    assert!(!Edit::can_delete(&g, Postgres, 0));
}

#[test]
fn partial_delete_keeps_remaining_drafts_aligned() {
    let mut g = Grid::default();
    g.rows = ["a", "b", "c"].map(|x| vec![Some(x.into())]).to_vec();
    let mut e = Edit::default();
    e.rows.insert(0, None);
    e.rows.insert(2, Some(vec![Some("draft".into())]));
    e.accept_prefix(&mut g, 1);
    assert_eq!(g.rows[1][0].as_deref(), Some("c"));
    assert_eq!(e.row(&g, 1)[0].as_deref(), Some("draft"));
}

#[test]
fn mongo_delete_requires_original_document_id() {
    let mut grid = Grid::default();
    grid.rows.push(vec![Some(r#"{"name":"x"}"#.into())]);
    grid.target = Some(write::Target {
        table: "items".into(),
        ..Default::default()
    });
    assert!(!Edit::can_delete(&grid, MongoDB, 0));
    grid.rows[0][0] = Some(r#"{"_id":"x"}"#.into());
    assert!(Edit::can_delete(&grid, MongoDB, 0));
    grid.target = None;
    assert!(!Edit::can_delete(&grid, MongoDB, 0));
}
