use super::*;

fn worker(engine: crate::config::Engine) -> Worker {
    let mut p = engine.new_profile();
    p.db = "demo".into();
    p.host = "127.0.0.1".into();
    p.port = 0;
    Worker {
        p,
        policy: Policy::for_tests(Permissions {
            sql_query: true,
            sql_dml: true,
            sql_ddl: true,
            sql_dcl: true,
            ..Default::default()
        }),
        objects: vec![("public".into(), "tasks".into())],
        driver: None,
        fields: Default::default(),
    }
}

fn request(sql: &str) -> Value {
    json!({"name":"oce_sql","arguments":{"connection":"demo","sql":sql}})
}

#[tokio::test]
async fn native_sql_checks_grants_before_any_io() {
    let mut w = worker(Postgres);
    let index = request(
        "CREATE UNIQUE INDEX ix ON public.tasks (external_id) WHERE external_id IS NOT NULL AND external_id <> ''",
    );
    for grant in [
        Permissions {
            ddl: true,
            ..Default::default()
        },
        Permissions {
            sql_query: true,
            sql_dml: true,
            sql_dcl: true,
            ..Default::default()
        },
    ] {
        w.policy = Policy::for_tests(grant);
        let e = w.dispatch(index.clone()).await.unwrap_err().to_string();
        assert!(e.contains("未授权"), "{e}");
    }
    w.policy = Policy::for_tests(Permissions {
        sql_ddl: true,
        ..Default::default()
    });
    for sql in [
        "SELECT 1",
        "DELETE FROM tasks WHERE id = 7",
        "GRANT SELECT ON TABLE tasks TO reader",
    ] {
        let e = w.dispatch(request(sql)).await.unwrap_err().to_string();
        assert!(e.contains("未授权"), "{sql}: {e}");
    }
    let mut forged = index.clone();
    forged["arguments"]["kind"] = json!("ddl");
    assert!(w.dispatch(forged).await.is_err());
    assert!(w.driver.is_none());
}

#[test]
fn native_sql_handles_real_ddl_and_nested_queries() {
    use Kind::*;
    for (engine, sql, kind) in [
        (
            Postgres,
            "-- task id\n CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS ix ON public.tasks (tenant_id, external_id) INCLUDE (name) WHERE external_id IS NOT NULL AND external_id <> '';",
            Ddl,
        ),
        (
            Postgres,
            "CREATE INDEX ix ON tasks USING gin (payload) WHERE status = 'pending'",
            Ddl,
        ),
        (
            Postgres,
            "CREATE INDEX ix ON tasks (lower(name) DESC) WHERE deleted_at IS NULL",
            Ddl,
        ),
        (
            Postgres,
            "ALTER TABLE tasks ALTER COLUMN name TYPE varchar(50)",
            Ddl,
        ),
        (
            Postgres,
            "WITH s AS (SELECT tenant_id, count(*) n FROM tasks GROUP BY tenant_id) SELECT * FROM s JOIN tenants t ON t.id=s.tenant_id",
            Query,
        ),
        (Postgres, "EXPLAIN SELECT ';' AS text FROM tasks", Query),
        (
            Postgres,
            "INSERT INTO tasks (id) VALUES (1) ON CONFLICT (id) DO UPDATE SET n = tasks.n + 1",
            Dml,
        ),
        (
            Postgres,
            "UPDATE tasks SET n=n+1 WHERE id=1 RETURNING id,n",
            Dml,
        ),
        (
            Postgres,
            "GRANT SELECT ON TABLE public.tasks TO reader",
            Dcl,
        ),
        (Postgres, "REVOKE UPDATE ON public.tasks FROM reader", Dcl),
        (
            ClickHouse,
            "SELECT toDate(ts), sum(v) FROM demo.events GROUP BY 1",
            Query,
        ),
        (
            ClickHouse,
            "CREATE TABLE metrics (ts DateTime, v UInt32) ENGINE = MergeTree ORDER BY ts",
            Ddl,
        ),
        (
            TDengine,
            "SELECT avg(v) FROM demo.meters WHERE ts > 100",
            Query,
        ),
        (TDengine, "CREATE TABLE meters (ts TIMESTAMP, v INT)", Ddl),
        (ClickHouse, "SHOW TABLES", Query),
        (TDengine, "SHOW TABLES", Query),
    ] {
        let plan = analyze(&worker(engine).p, sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
        assert_eq!(plan.kind, kind, "{sql}");
    }
}

#[test]
fn native_sql_rejects_unsupported_or_mixed_statements() {
    for (engine, sql) in [
        (Postgres, "-- only a comment"),
        (Postgres, "SELECT 1; /* separator */ DROP TABLE tasks"),
        (Postgres, "SELECT * INTO other FROM tasks"),
        (
            Postgres,
            "WITH gone AS (DELETE FROM tasks WHERE id=1 RETURNING *) SELECT * FROM gone",
        ),
        (Postgres, "EXPLAIN ANALYZE DELETE FROM tasks WHERE id=1"),
        (Postgres, "SELECT nextval('seq')"),
        (
            Postgres,
            "SELECT pg_catalog.set_config('search_path','other',false)",
        ),
        (Postgres, "SELECT * FROM other.public.tasks"),
        (Postgres, "SELECT * FROM tasks FOR UPDATE"),
        (Postgres, "DROP DATABASE other"),
        (Postgres, "CREATE TABLE other AS SELECT * FROM tasks"),
        (Postgres, "COPY tasks TO STDOUT"),
        (Postgres, "GRANT ALL ON DATABASE other TO someone"),
        (Postgres, "GRANT admin TO reader"),
        (Postgres, "ALTER TABLE tasks OWNER TO alice"),
        (Postgres, "DELETE FROM tasks"),
        (Postgres, "UPDATE tasks SET x=2"),
        (Postgres, "SET ROLE admin"),
        (Postgres, "BEGIN"),
        (
            ClickHouse,
            "SELECT * FROM demo.t JOIN other.users u ON u.id=t.id",
        ),
        (ClickHouse, "SELECT * FROM remote('localhost', 'test.t')"),
        (ClickHouse, "SELECT * FROM t SETTINGS readonly=0"),
        (ClickHouse, "SHOW TABLES FROM other"),
        (ClickHouse, "INSERT INTO other.x VALUES (1)"),
        (ClickHouse, "DROP TABLE other.tasks"),
        (ClickHouse, "CREATE TABLE t (id Int32) ENGINE = File(CSV)"),
        (TDengine, "USE other"),
        (TDengine, "DROP TABLE other.t"),
        (MongoDB, "SELECT 1"),
    ] {
        assert!(analyze(&worker(engine).p, sql).is_err(), "{sql}");
    }
}

// Only run against disposable loopback containers from tests/live.sh.
#[tokio::test]
#[ignore]
async fn live_native_sql() -> Result<()> {
    let token = std::env::var("OCE_FIXTURE_TOKEN")?;
    ensure!(
        token.len() == 32 && token.chars().all(|c| c.is_ascii_hexdigit()),
        "fixture token"
    );
    for (engine, port, name) in [(Postgres, "PG", "postgres"), (ClickHouse, "CH", "default")] {
        let mut w = worker(engine);
        w.p.db = name.into();
        w.p.port = std::env::var(port)?.parse()?;
        w.p.password = token.clone();
        let table = "oce_native_tasks";
        if engine == Postgres {
            for sql in [
                "CREATE TABLE oce_native_tasks (id INT PRIMARY KEY, external_id TEXT, name TEXT)",
                "CREATE UNIQUE INDEX CONCURRENTLY ix_native ON oce_native_tasks (external_id) INCLUDE (name) WHERE external_id IS NOT NULL AND external_id <> ''",
                "CREATE INDEX ix_native_lower ON oce_native_tasks (lower(name)) WHERE external_id IS NULL",
                "GRANT SELECT ON TABLE oce_native_tasks TO PUBLIC",
                "REVOKE SELECT ON TABLE oce_native_tasks FROM PUBLIC",
                "INSERT INTO oce_native_tasks VALUES (1,NULL,'a'),(2,NULL,'b'),(3,'','c'),(4,'','d'),(5,'X','e')",
            ] {
                w.dispatch(request(sql))
                    .await
                    .unwrap_or_else(|e| panic!("{sql}: {e}"));
            }
            assert!(
                w.dispatch(request("INSERT INTO oce_native_tasks VALUES (6,'X','f')"))
                    .await
                    .is_err()
            );
            let rows = w
                .dispatch(request(
                    "UPDATE oce_native_tasks SET name=upper(name) WHERE id=5 RETURNING name",
                ))
                .await?;
            assert_eq!(rows["rows"][0][0], "E");
            let rows = w
                .dispatch(request(
                    "WITH s AS (SELECT count(*) n FROM oce_native_tasks) SELECT n FROM s",
                ))
                .await?;
            assert_eq!(rows["rows"][0][0], "5");
            let rows = w.dispatch(request("SHOW transaction_read_only")).await?;
            assert_eq!(rows["rows"][0][0], "on");
        } else {
            for sql in [
                "CREATE TABLE oce_native_tasks (id UInt32, n Int32) ENGINE = MergeTree ORDER BY id",
                "INSERT INTO oce_native_tasks VALUES (1,2),(2,3)",
                "ALTER TABLE oce_native_tasks ADD COLUMN v Int32 DEFAULT 1",
                "ALTER TABLE oce_native_tasks UPDATE v=v+1 WHERE id=1",
                "ALTER TABLE oce_native_tasks DELETE WHERE id=9",
            ] {
                w.dispatch(request(sql))
                    .await
                    .unwrap_or_else(|e| panic!("{sql}: {e}"));
            }
            let rows = w
                .dispatch(request("SELECT sum(n) FROM oce_native_tasks"))
                .await?;
            assert_eq!(rows["rows"][0][0], "5");
        }
        assert!(w.objects.iter().any(|(_, t)| t == table));
        w.dispatch(request("DROP TABLE oce_native_tasks")).await?;
        assert!(!w.objects.iter().any(|(_, t)| t == table));
        println!("verified {engine:?} native SQL");
    }
    Ok(())
}

#[test]
fn native_sql_clickhouse_mutations_use_dml_permissions() {
    let p = worker(ClickHouse).p;
    for sql in [
        "ALTER TABLE demo.t UPDATE n=n+1 WHERE id=1",
        "ALTER TABLE t DELETE WHERE id IN (1,2)",
    ] {
        let plan = analyze(&p, sql).unwrap();
        assert_eq!(plan.kind, Kind::Dml);
        assert!(
            plan.check(Permissions {
                sql_ddl: true,
                ..Default::default()
            })
            .is_err()
        );
        plan.check(Permissions {
            sql_dml: true,
            ..Default::default()
        })
        .unwrap();
    }
    for sql in [
        "ALTER TABLE other.t UPDATE n=1 WHERE id=1",
        "ALTER TABLE demo.t DELETE WHERE id=1; SELECT 2",
        "ALTER TABLE t DELETE WHERE id IN (SELECT id FROM other.t)",
    ] {
        assert!(analyze(&p, sql).is_err(), "{sql}");
    }
}

#[test]
fn native_sql_mixed_reads_and_returning_require_query_grant() {
    let w = worker(Postgres);
    let dml = Permissions {
        sql_dml: true,
        ..Default::default()
    };
    for sql in [
        "INSERT INTO t SELECT id FROM other",
        "UPDATE t SET n=b.n FROM other b WHERE b.id=t.id",
        "DELETE FROM t USING other b WHERE b.id=t.id",
        "UPDATE t SET n=1 WHERE id=2 RETURNING id",
        "DELETE FROM t WHERE id IN (SELECT id FROM other)",
    ] {
        let plan = analyze(&w.p, sql).unwrap();
        assert!(plan.check(dml).is_err(), "{sql}");
        plan.check(Permissions {
            sql_query: true,
            ..dml
        })
        .unwrap();
    }
}
