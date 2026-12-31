use super::*;
fn worker(engine: crate::config::Engine) -> Worker {
    let mut p = engine.new_profile();
    p.host = "127.0.0.1".into();
    p.port = 0;
    p.db = "app".into();
    let schema = match engine {
        ClickHouse => "app",
        Postgres => "public",
        _ => "",
    };
    Worker {
        p,
        objects: vec![(schema.into(), "t".into())],
        policy: Policy::for_tests(Permissions {
            ddl: true,
            query: false,
            ..Default::default()
        }),
        driver: None,
        fields: Default::default(),
    }
}

#[tokio::test]
async fn ddl_is_checked_before_connecting() {
    let mut w = worker(ClickHouse);
    w.policy = Policy::for_tests(Permissions {
        insert: true,
        update: true,
        delete: true,
        ..Default::default()
    });
    let request = |args| json!({"name":"oce_ddl","arguments":args});
    let drop = request(json!({"action":"drop_table","table":"t"}));
    assert!(
        w.dispatch(drop.clone())
            .await
            .unwrap_err()
            .to_string()
            .contains("未授权")
    );
    w.policy = Policy::for_tests(Permissions {
        ddl: true,
        ..Default::default()
    });
    for args in [
        json!({"sql":"DROP TABLE t"}),
        json!({"action":"drop_table","table":"missing"}),
        json!({"action":"drop_table","table":"t","schema":"other"}),
        json!({"action":"drop_table","table":"t","cascade":true}),
        json!({"action":"drop_database","database":"other"}),
        json!({"action":"create_table","table":"a.b","columns":[{"name":"x","type":"String"}]}),
        json!({"action":"create_table","table":"new","columns":[{"name":"x","type":"String); DROP TABLE t --"}]}),
        json!({"action":"alter_table","table":"t","add":{"name":"x","type":"String"},"drop":"y"}),
        json!({"action":"create_index","table":"t","index":"ix","fields":[]}),
        json!({"action":"drop_index","table":"t","index":"idx`;DROP"}),
    ] {
        let error = w
            .dispatch(request(args.clone()))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            !error.contains("未授权") && !error.contains("连接") && !error.contains("未确认"),
            "{args} {error}"
        );
        assert!(w.driver.is_none());
    }
    w.policy = Policy::for_tests(Permissions::default());
    assert!(
        w.dispatch(drop)
            .await
            .unwrap_err()
            .to_string()
            .contains("未授权")
    );
}

#[test]
fn ddl_statements_are_scoped_and_engine_specific() -> Result<()> {
    let pg = worker(Postgres);
    let ch = worker(ClickHouse);
    let td = worker(TDengine);
    for (w, args, sql) in [
        (
            &pg,
            json!({"action":"create_table","table":"log","columns":[{"name":"id","type":"bigint"}],"primary_key":["id"]}),
            r#"CREATE TABLE "public"."log" ("id" BIGINT, PRIMARY KEY ("id"))"#,
        ),
        (
            &pg,
            json!({"action":"alter_table","table":"t","add":{"name":"x","type":"text"}}),
            r#"ALTER TABLE "public"."t" ADD COLUMN "x" TEXT"#,
        ),
        (
            &pg,
            json!({"action":"create_index","table":"t","index":"ix","fields":["x","y"],"unique":true}),
            r#"CREATE UNIQUE INDEX "ix" ON "public"."t" ("x", "y")"#,
        ),
        (
            &pg,
            json!({"action":"drop_index","index":"ix"}),
            r#"DROP INDEX "public"."ix""#,
        ),
        (
            &ch,
            json!({"action":"create_index","table":"t","index":"ix","fields":["x"]}),
            "ALTER TABLE `t` ADD INDEX `ix` `x` TYPE minmax GRANULARITY 1",
        ),
        (
            &ch,
            json!({"action":"drop_index","table":"t","index":"ix"}),
            "ALTER TABLE `t` DROP INDEX `ix`",
        ),
        (
            &ch,
            json!({"action":"truncate_table","table":"t"}),
            "TRUNCATE TABLE `t`",
        ),
        (
            &td,
            json!({"action":"create_table","table":"logs","columns":[{"name":"ts","type":"TIMESTAMP"},{"name":"v","type":"INT"}]}),
            "CREATE TABLE `logs` (`ts` TIMESTAMP, `v` INT)",
        ),
        (
            &td,
            json!({"action":"create_index","table":"t","index":"ix","fields":["site"]}),
            "CREATE INDEX `ix` ON `t` (`site`)",
        ),
        (
            &td,
            json!({"action":"drop_index","index":"ix"}),
            "DROP INDEX `ix`",
        ),
        (
            &pg,
            json!({"action":"create_database","database":"demo"}),
            r#"CREATE DATABASE "demo""#,
        ),
        (
            &pg,
            json!({"action":"drop_database","database":"app"}),
            r#"DROP DATABASE "app""#,
        ),
    ] {
        let (_, cmd, _) = prepare(w, args)?;
        assert!(matches!(cmd,Command::Sql(ref s) if s==sql), "{sql}");
    }
    for (w, args) in [
        (
            &pg,
            json!({"action":"create_table","table":"a".repeat(64),"columns":[{"name":"x","type":"int"}]}),
        ),
        (
            &pg,
            json!({"action":"create_table","schema":"pg_catalog","table":"a","columns":[{"name":"x","type":"int"}]}),
        ),
        (&pg, json!({"action":"drop_index","index":"ix","table":"t"})),
        (&td, json!({"action":"truncate_table","table":"t"})),
        (
            &td,
            json!({"action":"create_table","table":"logs","columns":[{"name":"i","type":"INT"}]}),
        ),
        (
            &ch,
            json!({"action":"create_index","table":"t","index":"ix","fields":["x"],"unique":true}),
        ),
    ] {
        assert!(prepare(w, args.clone()).is_err(), "{args}");
    }
    Ok(())
}

#[tokio::test]
async fn grouped_ddl_blocks_other_actions_before_connecting() {
    let mut w = worker(ClickHouse);
    for (ddl, database, cmd) in [
        (
            true,
            false,
            json!({"action":"create_database","database":"test"}),
        ),
        (
            true,
            false,
            json!({"action":"drop_database","database":"app"}),
        ),
        (
            false,
            true,
            json!({"action":"create_index","index":"ix","fields":["x"],"table":"t"}),
        ),
        (false, true, json!({"action":"drop_table","table":"t"})),
    ] {
        let mut raw = serde_json::to_value(Permissions::default()).unwrap();
        raw["ddl"] = json!(ddl);
        raw["database"] = json!(database);
        w.policy = Policy::for_tests(serde_json::from_value(raw).unwrap());
        let error = w
            .dispatch(json!({"name":"oce_ddl","arguments":cmd}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("未授权"), "{error}");
        assert!(w.driver.is_none());
    }
}
