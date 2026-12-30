use super::*;

fn worker() -> Worker {
    let mut p = ClickHouse.new_profile();
    p.host = "127.0.0.1".into();
    p.port = 0;
    p.db = "app".into();
    Worker {
        p,
        objects: vec![("app".into(), "t".into())],
        policy: Policy::for_tests(Permissions {
            query: false,
            batch: false,
            insert: true,
            update: true,
            delete: true,
            ..Default::default()
        }),
        driver: None,
        fields: Default::default(),
    }
}

#[tokio::test]
async fn many_rejects_invalid_batches_before_connecting() {
    let mut w = worker();
    for (name, args) in [
        ("oce_insert_many", json!({"rows":[]})),
        ("oce_insert_many", json!({"rows":vec![json!({"id":1});101]})),
        ("oce_insert_many", json!({"rows":[{"id":1},{}]})),
        ("oce_insert_many", json!({"rows":[{"id":1},{"other":1}]})),
        (
            "oce_insert_many",
            json!({"rows":[{"id":1}],"filter":{"id":2}}),
        ),
        ("oce_update_many", json!({"updates":[]})),
        (
            "oce_update_many",
            json!({"updates":[{"filter":{"id":1},"values":{"x":2}},{"filter":{},"values":{"x":3}}]}),
        ),
        (
            "oce_update_many",
            json!({"updates":[{"table":"u","filter":{"id":1},"values":{"x":2}}]}),
        ),
        (
            "oce_update_many",
            json!({"values":{"x":2},"filter":{"id":1},"updates":[{"filter":{"id":1},"values":{"x":3}}]}),
        ),
        ("oce_update_many", json!({"values":{},"filter":{"id":1}})),
        ("oce_delete_many", json!({"filter":{}})),
        ("oce_delete_many", json!({"filter":{"id":{"$in":[]}}})),
        (
            "oce_delete_many",
            json!({"filter":{"id":{"$in":vec![1;101]}}}),
        ),
        ("oce_delete_many", json!({"filter":{"id":{"$in":[1,null]}}})),
        (
            "oce_delete_many",
            json!({"filter":{"id":{"$in":[1,"bad'"]}}}),
        ),
        (
            "oce_delete_many",
            json!({"filter":{"id":{"$in":[1],"$ne":2}}}),
        ),
        ("oce_delete_many", json!({"filter":{"id":{"$ne":1}}})),
        (
            "oce_delete_many",
            json!({"filter":{"id":1},"schema":"other"}),
        ),
        ("oce_delete", json!({"filter":{"id":{"$in":[1]}}})),
    ] {
        let mut args = args;
        args["table"] = json!("t");
        let err = w
            .dispatch(json!({"name":name,"arguments":args}))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            !err.contains("未授权") && !err.contains("连接") && !err.contains("未确认"),
            "{name} {args}: {err}"
        );
        assert!(w.driver.is_none());
    }
}

#[tokio::test]
async fn many_sql_and_partial_update() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut w = worker();
    w.p.port = listener.local_addr()?.port();
    let server = tokio::spawn(async move {
        for (sql, status) in [
            ("INSERT INTO `t` (`id`, `x`) VALUES (1, 2), (2, 3)", 200),
            ("ALTER TABLE `t` UPDATE `x` = 7 WHERE `id` IN (1, 2)", 200),
            (
                "ALTER TABLE `t` DELETE WHERE `id` IN (1, 2) AND `x` = 7",
                200,
            ),
            ("ALTER TABLE `t` UPDATE `x` = 1 WHERE `id` = 1", 200),
            ("ALTER TABLE `t` UPDATE `x` = 2 WHERE `id` = 2", 500),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; sql.len()];
            reader.read_exact(&mut body).await.unwrap();
            assert_eq!(String::from_utf8(body).unwrap(), sql);
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    for (name, args) in [
        (
            "oce_insert_many",
            json!({"table":"t","rows":[{"id":1,"x":2},{"x":3,"id":2}]}),
        ),
        (
            "oce_update_many",
            json!({"table":"t","filter":{"id":{"$in":[1,2]}},"values":{"x":7}}),
        ),
        (
            "oce_delete_many",
            json!({"table":"t","filter":{"id":{"$in":[1,2]},"x":7}}),
        ),
    ] {
        let value = w.dispatch(json!({"name":name,"arguments":args})).await?;
        assert_eq!(value, json!({"submitted":true}));
    }
    let updates: Vec<_> = (1..=3)
        .map(|i| json!({"filter":{"id":i},"values":{"x":i}}))
        .collect();
    let error = w
        .dispatch(json!({"name":"oce_update_many","arguments":{"table":"t","updates":updates}}))
        .await
        .unwrap_err();
    let partial: Value = serde_json::from_str(&error.to_string())?;
    assert_eq!(partial["results"], json!([{"submitted":true}]));
    assert_eq!(partial["failed_index"], 1);
    assert_eq!(partial["skipped"], 1);
    server.await?;
    Ok(())
}

pub(super) async fn check_live_batch(w: &mut Worker, table: &str) -> Result<()> {
    let filter = json!({"id":{"$in":[1,2]}});
    for (name, mut args, expected) in [
        (
            "oce_insert_many",
            json!({"rows":[{"id":1,"val":0},{"val":0,"id":2},{"id":3,"val":9}]}),
            vec![0, 0, 9],
        ),
        (
            "oce_update_many",
            json!({"filter":filter,"values":{"val":1}}),
            vec![1, 1, 9],
        ),
        (
            "oce_update_many",
            json!({"updates":[{"filter":{"id":1},"values":{"val":2}},{"filter":{"id":2},"values":{"val":3}}]}),
            vec![2, 3, 9],
        ),
        ("oce_delete_many", json!({"filter":filter}), vec![9]),
    ] {
        args["table"] = json!(table);
        let result = w.dispatch(json!({"name":name,"arguments":args})).await?;
        if args.get("updates").is_some() {
            assert_eq!(result["results"].as_array().unwrap().len(), 2);
        } else if w.p.engine == ClickHouse {
            assert_eq!(result["submitted"], true);
        } else {
            assert_eq!(
                result["affected"],
                if name == "oce_insert_many" { 3 } else { 2 }
            );
        }
        for attempt in 0..50 {
            let rows = w
                .run(json!({"table":table,"fields":["val"],"sort":"id"}))
                .await?;
            let actual = if w.p.engine == MongoDB {
                rows["documents"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|d| d["val"].as_i64().unwrap())
                    .collect::<Vec<_>>()
            } else {
                rows["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r[0].as_str().unwrap().parse::<i64>().unwrap())
                    .collect()
            };
            if actual == expected {
                break;
            }
            ensure!(
                w.p.engine == ClickHouse && attempt < 49,
                "{name}: {actual:?}, expected {expected:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    if w.p.engine == MongoDB {
        let error = w
            .dispatch(json!({"name":"oce_insert_many","arguments":{"table":table,
            "rows":[{"_id":1},{"_id":1},{"_id":2}]}}))
            .await
            .unwrap_err();
        let partial: Value = serde_json::from_str(&error.to_string())?;
        assert_eq!(partial["affected"], 1);
        assert_eq!(partial["failed_index"], 1);
        assert_eq!(partial["skipped"], 1);
    }
    Ok(())
}

#[test]
fn many_accepts_maximum_rows_and_mongo_object_ids() -> Result<()> {
    use mongodb::bson::oid::ObjectId;
    let p = MongoDB.new_profile();
    let rows: Vec<_> = (0..100).map(|i| json!({"id":i})).collect();
    let data = changes("oce_insert_many", json!({"table":"t","rows":rows}))?;
    let commands = Command::prepare(&p, "oce_insert_many", data)?;
    assert!(matches!(commands.as_slice(),[Command::Insert(docs)] if docs.len()==100));
    let id = ObjectId::new();
    let filter = json!({"_id":{"$in":[{"$oid":id.to_hex()}]}});
    let data = changes("oce_delete_many", json!({"table":"t","filter":filter}))?;
    let commands = Command::prepare(&p, "oce_delete_many", data)?;
    assert!(matches!(commands.as_slice(), [Command::Delete(f)] if f==&doc!{"_id":{"$in":[id]}}));
    Ok(())
}
