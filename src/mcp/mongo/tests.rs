use super::*;

fn worker(perms: Permissions) -> Worker {
    let mut p = MongoDB.new_profile();
    p.db = "app".into();
    Worker {
        p,
        policy: Policy::for_tests(perms),
        objects: vec![("".into(), "t".into()), ("".into(), "dest".into())],
        driver: None,
        fields: Default::default(),
    }
}
fn all() -> Permissions {
    Permissions {
        mongo_query: true,
        mongo_write: true,
        mongo_ddl: true,
        ..Default::default()
    }
}
fn request(command: Value) -> Value {
    json!({"name":"oce_mongo","arguments":{"command":command}})
}

#[tokio::test]
async fn native_mongo_rejects_unauthorized_before_io() {
    let read = Permissions {
        mongo_query: true,
        ..Default::default()
    };
    let write = Permissions {
        mongo_write: true,
        ..Default::default()
    };
    let ddl = Permissions {
        mongo_ddl: true,
        ..Default::default()
    };
    for (p, cmd) in [
        (
            Permissions {
                query: true,
                ddl: true,
                sql_query: true,
                insert: true,
                ..Default::default()
            },
            json!({"find":"t"}),
        ),
        (read, json!({"insert":"t","documents":[{"x":1}]})),
        (
            read,
            json!({"aggregate":"t","pipeline":[{"$merge":"dest"}]}),
        ),
        (read, json!({"drop":"t"})),
        (
            write,
            json!({"findAndModify":"t","query":{"a":1},"remove":true}),
        ),
        (write, json!({"find":"t"})),
        (
            write,
            json!({"createIndexes":"t","indexes":[{"key":{"x":1},"name":"a"}]}),
        ),
        (
            ddl,
            json!({"delete":"t","deletes":[{"q":{"a":1},"limit":1}]}),
        ),
        (ddl, json!({"listCollections":1})),
        (
            Permissions {
                mongo_write: true,
                ..read
            },
            json!({"aggregate":"t","pipeline":[{"$out":"dest"}]}),
        ),
    ] {
        let mut w = worker(p);
        assert!(w.dispatch(request(cmd.clone())).await.is_err(), "{cmd}");
        assert!(w.driver.is_none(), "{cmd}");
    }
    let mut w = worker(all());
    for cmd in [
        json!({"find":"t","$db":"elsewhere"}),
        json!({"find":"t","drop":"t"}),
        json!({"find":"system.users"}),
        json!({"insert":"unknown","documents":[{"a":1}]}),
        json!({"update":"t","updates":[{"q":{},"u":{"$set":{"z":1}}}]}),
        json!({"delete":"t","deletes":[{"q":{"a":1},"limit":1},{"q":{},"limit":0}]}),
        json!({"findAndModify":"t","remove":true}),
        json!({"insert":"t","documents":[{"n":1}],"writeConcern":{"w":0}}),
        json!({"find":"t","filter":{"$where":"return true"}}),
        json!({"aggregate":"t","pipeline":[{"$facet":{"items":[{"$out":"dest"}]}}]}),
        json!({"aggregate":"t","pipeline":[{"$lookup":{"from":{"db":"other","coll":"t"},"as":"c"}}]}),
        json!({"aggregate":"t","pipeline":[{"$lookup":{"from":"dest","pipeline":[{"$currentOp":{}}],"as":"c"}}]}),
        json!({"aggregate":"t","pipeline":[{"$unionWith":{"db":"other","coll":"t"}}]}),
        json!({"aggregate":"t","pipeline":[{"$graphLookup":{"from":"system.users"}}]}),
        json!({"aggregate":"t","pipeline":[{"$merge":{"into":{"db":"other","coll":"t"}}}]}),
        json!({"aggregate":"t","pipeline":[{"$out":{"db":"other","coll":"t"}}]}),
        json!({"aggregate":"t","pipeline":[{"$set":{"x":{"$function":{"body":"x"}}}}]}),
        json!({"aggregate":"t","pipeline":[{"$changeStream":{}}]}),
        json!({"explain":{"delete":"t","deletes":[{"q":{"a":1},"limit":1}]}}),
        json!({"explain":{"aggregate":"t","pipeline":[{"$out":"dest"}]}}),
        json!({"dropDatabase":1}),
        json!({"eval":"1"}),
        json!({"getMore":5,"collection":"t"}),
        json!({"create":"t","viewOn":"system.users"}),
    ] {
        assert!(w.dispatch(request(cmd.clone())).await.is_err(), "{cmd}");
        assert!(w.driver.is_none(), "{cmd}");
    }
    assert!(
        w.dispatch(
            json!({"name":"oce_mongo","arguments":{"database":"other","command":{"find":"t"}}})
        )
        .await
        .is_err()
    );
    w.p.engine = Postgres;
    assert!(w.dispatch(request(json!({"find":"t"}))).await.is_err());
    assert!(w.driver.is_none());
}

#[tokio::test]
#[ignore = "requires the disposable MongoDB fixture from tests/live.sh"]
async fn live_native_mongo() -> Result<()> {
    let mut w = worker(all());
    w.objects.clear();
    w.p.host = "127.0.0.1".into();
    w.p.port = std::env::var("MG")?.parse()?;
    w.p.user = "demo".into();
    w.p.password = std::env::var("OCE_FIXTURE_TOKEN")?;
    ensure!(
        w.p.password.len() == 32 && w.p.password.bytes().all(|x| x.is_ascii_hexdigit()),
        "fixture token"
    );
    let t = "oce_native_mongo";
    let dest = "oce_native_mongo_dest";
    macro_rules! run {
        ($($cmd:tt)*) => {{
            let cmd=json!($($cmd)*);
            let name=cmd.as_object().unwrap().keys().next().unwrap().clone();
            w.dispatch(request(cmd)).await.map_err(|e|anyhow::anyhow!("{name}: {e}"))?
        }}
    }
    for name in [t, dest] {
        run!({"create":name});
    }
    assert_eq!(
        run!({"listCollections":1,"filter":{"name":t}})["documents"][0]["name"],
        t
    );
    run!({"collMod":t,"validationLevel":"moderate"});
    run!({"createIndexes":t,"indexes":[{"name":"ix","key":{"z":1,"a":-1},"unique":true,"partialFilterExpression":{"z":{"$exists":true}}}]});
    let indexes = run!({"listIndexes":t});
    let key = indexes["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "ix")
        .unwrap()["key"]
        .as_object()
        .unwrap();
    assert_eq!(key.keys().next().unwrap(), "z");
    let oid = json!({"$oid":"507f1f77bcf86cd799439011"});
    assert_eq!(
        run!({"insert":t,"documents":[{"_id":oid,"z":1,"a":2},{"a":2},{"a":2}]})["n"],
        3
    );
    assert!(
        w.dispatch(request(json!({"insert":t,"documents":[{"z":1,"a":2}]})))
            .await
            .is_err()
    );
    assert_eq!(
        run!({"find":t,"filter":{"_id":oid}})["documents"][0]["_id"],
        oid
    );
    assert_eq!(
        run!({"update":t,"updates":[{"q":{"z":1},"u":{"$inc":{"a":1}}}]})["nModified"],
        1
    );
    assert_eq!(
        run!({"findAndModify":t,"query":{"z":1},"update":{"$inc":{"a":1}},"new":true})["value"]["a"],
        4
    );
    assert_eq!(run!({"count":t,"query":{"a":4}})["n"], 1);
    assert_eq!(
        run!({"distinct":t,"key":"a"})["values"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(run!({"explain":{"find":t,"filter":{"z":1}}})["queryPlanner"].is_object());
    assert_eq!(run!({"dbStats":1})["db"], "app");
    assert_eq!(run!({"collStats":t})["count"], 3);
    run!({"aggregate":t,"pipeline":[{"$match":{"z":1}},{"$merge":dest}]});
    let joined = run!({"aggregate":t,"pipeline":[{"$match":{"z":1}},{"$lookup":{"from":dest,"localField":"z","foreignField":"z","as":"hit"}}]});
    assert_eq!(joined["documents"][0]["hit"][0]["a"], 4);
    run!({"aggregate":t,"pipeline":[{"$out":dest}]});
    assert_eq!(run!({"count":dest})["n"], 3);
    assert_eq!(
        run!({"delete":t,"deletes":[{"q":{"z":1},"limit":1}]})["n"],
        1
    );
    run!({"dropIndexes":t,"index":"ix"});
    run!({"createIndexes":t,"indexes":[{"key":{"externalId":1},"name":"uniq_external_id","unique":true,"partialFilterExpression":{"externalId":{"$type":"string","$gt":""}}}]});
    run!({"insert":t,"documents":[{"externalId":null},{"externalId":null},{"externalId":""},{"externalId":""},{"externalId":"X"}]});
    assert!(
        w.dispatch(request(
            json!({"insert":t,"documents":[{"externalId":"X"}]})
        ))
        .await
        .is_err()
    );
    let merged = run!({"aggregate":t,"pipeline":[{"$unionWith":{"coll":dest,"pipeline":[{"$match":{"a":4}}]}},{"$count":"total"}]});
    assert_eq!(merged["documents"][0]["total"], 8);
    let batch = vec![json!({"a":0}); 100];
    for _ in 0..2 {
        run!({"insert":t,"documents":batch});
    }
    let data = run!({"find":t,"batchSize":13});
    assert_eq!(data["more"], true);
    assert_eq!(data["documents"].as_array().unwrap().len(), 200);
    for name in [t, dest] {
        run!({"drop":name});
    }
    Ok(())
}
