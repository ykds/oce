use super::*;
use mongodb::bson::{Document, doc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

// Speak the minimal handshake and OP_MSG subset needed by the real driver.
async fn respond(mut stream: TcpStream, tx: mpsc::UnboundedSender<(u16, Document)>, replica: bool) {
    while let Ok(len) = stream.read_i32_le().await {
        assert!((16..65536).contains(&len));
        let id = stream.read_i32_le().await.unwrap();
        let _ = stream.read_i32_le().await.unwrap();
        let op = stream.read_i32_le().await.unwrap();
        let mut body = vec![0u8; len as usize - 16];
        stream.read_exact(&mut body).await.unwrap();
        let legacy = op == 2004;
        let start = if legacy {
            body[4..].iter().position(|&b| b == 0).unwrap() + 13
        } else {
            5
        };
        let msg = Document::from_reader(&body[start..]).unwrap();
        let response = if msg.contains_key("aggregate") {
            let describe = msg.get_array("pipeline").unwrap()[0]
                .as_document()
                .unwrap()
                .contains_key("$limit");
            tx.send((stream.peer_addr().unwrap().port(), msg)).unwrap();
            if describe {
                doc! {"ok":1.0,"cursor":{"id":0i64,"ns":"app.devices","firstBatch":[
                {"fields":[{"name":"n","type":"int"}]},
                {"fields":[{"name":"n","type":"double"}]}]}}
            } else {
                doc! {"ok":1.0,"cursor":{"id":0i64,"ns":"app.devices","firstBatch":[{"n":1},{"n":2}]}}
            }
        } else if [
            "create",
            "drop",
            "createIndexes",
            "dropIndexes",
            "dropDatabase",
        ]
        .iter()
        .any(|key| msg.contains_key(key))
        {
            let fail = msg.get_str("drop") == Ok("blocked");
            tx.send((stream.peer_addr().unwrap().port(), msg)).unwrap();
            if fail {
                doc! {"ok":0.0,"errmsg":"fixture denied","code":13}
            } else {
                doc! {"ok":1.0}
            }
        } else {
            let mut hello = doc! {"ok":1.0,"ismaster":true,"isWritablePrimary":true,"minWireVersion":0,"maxWireVersion":17,
            "maxBsonObjectSize":16777216,"maxMessageSizeBytes":48000000,"maxWriteBatchSize":100000};
            if replica {
                let address = stream.local_addr().unwrap().to_string();
                hello.extend(
                    doc! {"setName":"rs0","hosts":[&address],"primary":&address,"me":&address},
                );
            }
            hello
        };
        let mut buf = vec![0; if legacy { 36 } else { 21 }];
        if legacy {
            buf[32] = 1
        }
        response.to_writer(&mut buf).unwrap();
        let n = buf.len() as i32;
        buf[..4].copy_from_slice(&n.to_le_bytes());
        buf[4] = 1;
        buf[8..12].copy_from_slice(&id.to_le_bytes());
        buf[12..16].copy_from_slice(&(if legacy { 1i32 } else { 2013 }).to_le_bytes());
        stream.write_all(&buf).await.unwrap();
    }
}

#[tokio::test]
async fn reuses_driver_and_projects_on_server() {
    exercise_driver(false).await;
}

#[tokio::test]
async fn discovers_primary_from_second_seed() {
    exercise_driver(true).await;
}

async fn exercise_driver(replica: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut p = MongoDB.new_profile();
    p.host = "127.0.0.1".into();
    p.port = listener.local_addr().unwrap().port();
    p.db = "app".into();
    let offline = tokio::net::TcpSocket::new_v4().unwrap();
    if replica {
        offline.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        p.import_nodes(&format!(
            "mongodb://{},{}/app?replicaSet=rs0&readPreference=primaryPreferred",
            offline.local_addr().unwrap(),
            p.addresses()
        ))
        .unwrap();
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            tokio::spawn(respond(s, tx.clone(), replica));
        }
    });
    let mut cache = None;
    let mut first = None;
    for _ in 0..3 {
        let q:Query=serde_json::from_value(json!({"table":"devices","filter":{"site":"A"},"sort":"ts","descending":true,"fields":["n"],"limit":1})).unwrap();
        let result = execute(&p, q, &mut cache).await.unwrap();
        assert_eq!(result, json!({"documents":[{"n":1}],"more":true}));
        let (port, cmd) = rx.recv().await.unwrap();
        assert_eq!(*first.get_or_insert(port), port);
        assert_eq!(cmd.get_str("$db").unwrap(), "app");
        let stages = cmd.get_array("pipeline").unwrap();
        assert_eq!(
            stages[0].as_document().unwrap(),
            &doc! {"$match":{"site":"A"}}
        );
        assert_eq!(stages[1].as_document().unwrap(), &doc! {"$sort":{"ts":-1}});
        assert_eq!(stages[2].as_document().unwrap(), &doc! {"$limit":2i64});
        assert_eq!(
            stages[3].as_document().unwrap(),
            &doc! {"$project":{"n":1,"_id":0}}
        );
    }

    let mut fields = crate::mcp::fields::Cache::default();
    for cached in [false, true] {
        let result = fields
            .describe(&p, String::new(), "devices".into(), false, &mut cache)
            .await
            .unwrap();
        assert_eq!(
            result,
            json!({"sampled_documents":2,"inferred":true,"cached":cached,"fields":[{"name":"n","types":["double","int"]}]})
        );
    }
    let (port, cmd) = rx.recv().await.unwrap();
    assert_eq!(first, Some(port));
    let pipeline = cmd.get_array("pipeline").unwrap();
    assert_eq!(pipeline[0].as_document().unwrap(), &doc! {"$limit":8});
    assert!(pipeline[1].to_string().contains("$objectToArray"));
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn ddl_mongo_commands_update_only_confirmed_catalog_entries() -> Result<()> {
    use crate::mcp::{Permissions, Policy, Worker};
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let mut p = MongoDB.new_profile();
    p.host = "127.0.0.1".into();
    p.port = listener.local_addr()?.port();
    p.db = "app".into();
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            tokio::spawn(respond(s, tx.clone(), false));
        }
    });
    let mut worker = Worker {
        p,
        policy: Policy::for_tests(Permissions {
            ddl: true,
            ..Default::default()
        }),
        objects: vec![("".into(), "blocked".into())],
        driver: None,
        fields: Default::default(),
    };
    let request = |args| json!({"name":"oce_ddl","arguments":args});
    let describe = json!({"name":"oce_describe","arguments":{"table":"events"}});
    for (args, expected) in [
        (
            json!({"action":"create_table","table":"events"}),
            doc! {"create":"events"},
        ),
        (
            json!({"action":"create_index","table":"events","index":"ix","fields":["ts","site"],"unique":true}),
            doc! {"createIndexes":"events","indexes":[{"key":{"ts":1,"site":1},"name":"ix","unique":true}]},
        ),
        (
            json!({"action":"drop_index","table":"events","index":"ix"}),
            doc! {"dropIndexes":"events","index":"ix"},
        ),
        (
            json!({"action":"drop_table","table":"events"}),
            doc! {"drop":"events"},
        ),
    ] {
        worker.dispatch(request(args)).await?;
        let (_, msg) = rx.recv().await.unwrap();
        assert_eq!(msg.get_str("$db")?, "app");
        for (k, v) in expected {
            assert_eq!(msg.get(&k), Some(&v));
        }
        if !msg.contains_key("drop") {
            for cached in [false, true] {
                assert_eq!(worker.dispatch(describe.clone()).await?["cached"], cached);
            }
            assert!(rx.recv().await.unwrap().1.contains_key("aggregate"));
        }
    }
    assert!(worker.dispatch(describe).await.is_err());
    assert!(
        worker
            .dispatch(request(json!({"action":"drop_table","table":"blocked"})))
            .await
            .is_err()
    );
    assert_eq!(rx.recv().await.unwrap().1.get_str("drop")?, "blocked");
    assert_eq!(worker.objects, vec![(String::new(), "blocked".to_owned())]);
    for action in ["truncate_table", "alter_table"] {
        assert!(
            worker
                .dispatch(request(json!({"action":action,"table":"blocked"})))
                .await
                .is_err()
        );
    }
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[tokio::test]
async fn native_mongo_driver_receives_current_db_and_ordered_bson() -> Result<()> {
    use crate::mcp::{Permissions, Policy, Worker};
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let mut p = MongoDB.new_profile();
    p.host = "127.0.0.1".into();
    p.port = listener.local_addr()?.port();
    p.db = "app".into();
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            tokio::spawn(respond(s, tx.clone(), false));
        }
    });
    let mut perms = serde_json::to_value(Permissions::default())?;
    perms["mongo_query"] = json!(true);
    let mut w = Worker {
        p,
        policy: Policy::for_tests(serde_json::from_value(perms.clone())?),
        objects: vec![("".into(), "devices".into())],
        driver: None,
        fields: Default::default(),
    };
    let req = |command: Value| json!({"name":"oce_mongo","arguments":{"connection":"app","command":command}});
    let index = json!({"indexes":[{"name":"ix","key":{"z":1,"a":-1},"partialFilterExpression":{"id":{"$exists":true}}}],"createIndexes":"devices"});
    assert!(w.dispatch(req(index.clone())).await.is_err());
    assert!(w.driver.is_none());
    let r = w
        .dispatch(req(
            json!({"pipeline":[{"$sort":{"z":1,"a":-1}}],"aggregate":"devices"}),
        ))
        .await?;
    assert_eq!(r, json!({"documents":[{"n":1},{"n":2}],"more":false}));
    let (_, msg) = rx.recv().await.unwrap();
    assert_eq!(msg.keys().next().unwrap(), "aggregate");
    assert_eq!(msg.get_str("$db")?, "app");
    assert_eq!(
        msg.get_array("pipeline")?[0]
            .as_document()
            .unwrap()
            .get_document("$sort")?
            .keys()
            .next()
            .unwrap(),
        "z"
    );
    perms["mongo_query"] = json!(false);
    perms["mongo_ddl"] = json!(true);
    w.policy = Policy::for_tests(serde_json::from_value(perms)?);
    w.dispatch(req(index)).await?;
    let (_, msg) = rx.recv().await.unwrap();
    assert_eq!(msg.keys().next().unwrap(), "createIndexes");
    assert_eq!(
        msg.get_array("indexes")?[0]
            .as_document()
            .unwrap()
            .get_document("key")?
            .keys()
            .next()
            .unwrap(),
        "z"
    );
    w.dispatch(req(json!({"create":"events"}))).await?;
    assert!(w.objects.iter().any(|(_, t)| t == "events"));
    w.dispatch(req(json!({"drop":"events"}))).await?;
    assert!(!w.objects.iter().any(|(_, t)| t == "events"));
    Ok(())
}
