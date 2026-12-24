use super::*;
use crate::db;
use Section::*;

#[test]
fn settings_sections_are_engine_specific() {
    assert!(sections(Postgres).contains(&Storage));
    assert!(sections(MongoDB).contains(&Validator));
    assert!(!sections(MongoDB).contains(&Fields));
    assert!(sections(TDengine).contains(&Tags));
    for engine in [Postgres, ClickHouse, TDengine, MongoDB] {
        assert_eq!(sections(engine).first(), Some(&Basic));
        assert!(sections(engine).contains(&Definition));
    }
}

#[test]
fn settings_queries_scope_names_and_preserve_overrides() {
    let sql = postgres(Storage, "s'x", r"a\'b");
    assert!(sql.contains(r"E's''x'") && sql.contains(r"E'a\\''b'"));
    assert!(sql.contains("pg_options_to_table") && sql.contains("pg_settings"));
    assert!(sql.contains("fillfactor") && sql.contains("autovacuum_analyze_scale_factor"));
    let ddl = postgres(Definition, "public", "devices");
    assert!(ddl.contains("pg_get_constraintdef") && ddl.contains("reloptions"));
    assert_eq!(
        clickhouse(Definition, "a", "t`x"),
        "SHOW CREATE TABLE `a`.`t``x`"
    );
    assert!(td_name("foo`; drop table t").is_err());
}

#[tokio::test]
#[ignore = "read-only checks on local demo databases"]
async fn settings_demo() -> anyhow::Result<()> {
    for (engine, prefix, ws) in [
        (Postgres, "PG", false),
        (ClickHouse, "CH", false),
        (MongoDB, "MG", false),
        (TDengine, "TD", false),
        (TDengine, "TD", true),
    ] {
        let mut p = engine.new_profile();
        p.db = "oce_demo".into();
        p.host = "127.0.0.1".into();
        p.ws = ws;
        p.port = std::env::var(format!("{prefix}_PORT"))?.parse()?;
        p.user = std::env::var(format!("{prefix}_USER"))?;
        p.password = std::env::var(format!("{prefix}_PASS"))?;
        if engine == Postgres {
            let (client, _guard) = pg_connect(&p, true).await?;
            let fixture = format!(
                "WITH obj AS (SELECT 'r' AS relkind,'heap' AS amname,ARRAY['fillfactor=80','autovacuum_vacuum_scale_factor=0.05','autovacuum_analyze_scale_factor=0.02'] AS reloptions) {}",
                include_str!("storage.sql")
            );
            let grid = pg_read(&client, &fixture, false).await?;
            for (name, value) in [
                ("fillfactor", "80"),
                ("autovacuum_vacuum_scale_factor", "0.05"),
                ("autovacuum_analyze_scale_factor", "0.02"),
            ] {
                let row = grid
                    .rows
                    .iter()
                    .find(|r| r[0].as_deref() == Some(name))
                    .unwrap();
                assert_eq!(row[1].as_deref(), Some(value));
                assert!(row[2].is_some());
            }
        }
        for &section in sections(engine) {
            println!("{engine:?} {ws} {section:?}");
            let g = db::execute(
                p.clone(),
                "public".into(),
                "events".into(),
                db::Request::Settings(section),
            )
            .await?;
            if matches!(section, Basic | Fields | Definition | Storage) {
                assert!(!g.rows.is_empty());
            }
            if section == Definition {
                assert!(
                    g.rows[0]
                        .last()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .contains("events")
                );
            }
        }
    }
    Ok(())
}
