#[cfg(test)]
mod tests;
use super::*;
use crate::config::Engine;
use Section::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Basic,
    Fields,
    Indexes,
    Constraints,
    Storage,
    Stats,
    Definition,
    Tags,
    Validator,
    Options,
    Keys,
}

pub fn sections(engine: Engine) -> &'static [Section] {
    match engine {
        Postgres => &[
            Basic,
            Fields,
            Indexes,
            Constraints,
            Storage,
            Stats,
            Definition,
        ],
        ClickHouse => &[Basic, Keys, Fields, Indexes, Stats, Definition],
        MongoDB => &[Basic, Options, Validator, Indexes, Stats, Definition],
        TDengine => &[Basic, Fields, Tags, Definition],
    }
}

pub(super) async fn read(p: &Profile, schema: &str, table: &str, section: Section) -> Result<Grid> {
    ensure!(
        sections(p.engine).contains(&section) && !table.is_empty(),
        "无效的设置分区"
    );
    let mut grid = match p.engine {
        Postgres => {
            let query = postgres(section, schema, table);
            #[cfg(feature = "mirror")]
            if p.id == "demo"
                && p.host == "127.0.0.1"
                && std::env::var_os("OCE_SCHEMA_FIXTURE").is_some()
            {
                let mut fixture = p.clone();
                fixture.engine = ClickHouse;
                return http_read(&http_client(&fixture)?, &fixture, &query, false).await;
            }
            let (client, _guard) = pg_connect(p, true).await?;
            client.batch_execute("SET search_path = pg_catalog").await?;
            pg_read(&client, &query, false).await?
        }
        ClickHouse => {
            http_read(
                &http_client(p)?,
                p,
                &clickhouse(section, &p.db, table),
                false,
            )
            .await?
        }
        MongoDB => collection(p, table, section).await?,
        TDengine => td(p, table, section).await?,
    };
    if section == Definition {
        ensure!(!grid.limited, "定义过大，无法完整显示");
        if let Some(row) = grid.rows.first_mut() {
            let sql = row
                .pop()
                .flatten()
                .ok_or_else(|| anyhow::anyhow!("当前对象不支持生成定义"))?;
            *row = vec![Some(sql)];
            grid.cols = vec!["定义".into()];
        }
    }
    Ok(grid)
}

fn postgres(section: Section, schema: &str, table: &str) -> String {
    let literal = |s: &str| format!("E'{}'", s.replace('\\', "\\\\").replace('\'', "''"));
    let body = match section {
        Basic => {
            r#"SELECT nspname AS "Schema",relname AS "名称",
            CASE relkind WHEN 'r' THEN '普通表' WHEN 'p' THEN '分区表' WHEN 'v' THEN '视图' WHEN 'f' THEN '外部表' ELSE relkind::text END AS "类型",
            pg_get_userbyid(relowner) AS "所有者",amname AS "访问方法",
            (SELECT spcname FROM pg_tablespace WHERE oid=coalesce(nullif(reltablespace,0),(SELECT dattablespace FROM pg_database WHERE datname=current_database()))) AS "表空间",
            pg_get_partkeydef(oid) AS "分区键",pg_get_expr(relpartbound,oid) AS "分区边界",
            (SELECT string_agg(inhparent::regclass::text,', ') FROM pg_inherits WHERE inhrelid=obj.oid) AS "父表",
            obj_description(oid,'pg_class') AS "注释" FROM obj"#
        }
        Fields => {
            r#"SELECT attname AS "字段",format_type(atttypid,atttypmod) AS "类型",
            CASE WHEN attnotnull THEN '否' ELSE '是' END AS "允许空值",
            pg_get_expr(adbin,adrelid) AS "默认值或生成表达式",col_description(attrelid,attnum) AS "注释"
            FROM pg_attribute JOIN obj ON attrelid=obj.oid LEFT JOIN pg_attrdef ON adrelid=attrelid AND adnum=attnum
            WHERE attnum>0 AND NOT attisdropped ORDER BY attnum"#
        }
        Indexes => {
            r#"SELECT indexrelid::regclass AS "索引",pg_get_indexdef(indexrelid) AS "定义" FROM pg_index JOIN obj ON indrelid=obj.oid ORDER BY 1"#
        }
        Constraints => {
            r#"SELECT conname AS "约束",pg_get_constraintdef(c.oid) AS "定义" FROM pg_constraint c JOIN obj ON conrelid=obj.oid ORDER BY 1"#
        }
        Storage => include_str!("storage.sql"),
        Stats => {
            r#"SELECT n_live_tup AS "估计有效行",n_dead_tup AS "估计死行",pg_size_pretty(pg_table_size(relid)) AS "表大小",
            pg_size_pretty(pg_indexes_size(relid)) AS "索引大小",last_vacuum AS "上次清理",last_autovacuum AS "上次自动清理",
            last_analyze AS "上次分析",last_autoanalyze AS "上次自动分析" FROM pg_stat_all_tables JOIN obj ON relid=obj.oid"#
        }
        Definition => include_str!("definition.sql"),
        _ => unreachable!(),
    };
    format!(
        "WITH obj AS (SELECT c.*,n.nspname,a.amname FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace LEFT JOIN pg_am a ON a.oid=c.relam WHERE n.nspname={} AND c.relname={})\n{body}",
        literal(schema),
        literal(table)
    )
}

fn clickhouse(section: Section, db: &str, t: &str) -> String {
    let ident = |s: &str| format!("`{}`", s.replace('\\', "\\\\").replace('`', "``"));
    let literal = |s: &str| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"));
    let (fields, source, key) = match section {
        Basic => (
            "database AS `数据库`,name AS `表名`,engine AS `引擎`,comment AS `注释`,engine_full AS `引擎定义`",
            "tables",
            "name",
        ),
        Keys => (
            "sorting_key AS `排序键`,partition_key AS `分区键`,primary_key AS `主键`,sampling_key AS `采样键`,create_table_query AS `完整定义（含 TTL 和 SETTINGS）`",
            "tables",
            "name",
        ),
        Fields => (
            "name AS `字段`,type AS `类型`,default_kind AS `默认方式`,default_expression AS `表达式`,comment AS `注释`,compression_codec AS `压缩`",
            "columns",
            "table",
        ),
        Indexes => (
            "name AS `跳数索引`,type_full AS `类型`,expr AS `表达式`,granularity AS `粒度`",
            "data_skipping_indices",
            "table",
        ),
        Stats => (
            "total_rows AS `行数`,total_bytes AS `字节数`,metadata_modification_time AS `元数据更新时间`",
            "tables",
            "name",
        ),
        Definition => return format!("SHOW CREATE TABLE {}.{}", ident(db), ident(t)),
        _ => unreachable!(),
    };
    format!(
        "SELECT {fields} FROM system.{source} WHERE database={} AND {key}={}",
        literal(db),
        literal(t)
    )
}

fn td_name(s: &str) -> Result<String> {
    ensure!(
        !s.contains(['`', '\\', '\'', '\0']),
        "当前不支持此 TDengine 对象名称"
    );
    Ok(format!("`{s}`"))
}

async fn td(p: &Profile, t: &str, section: Section) -> Result<Grid> {
    let table = td_name(t)?;
    td_name(&p.db)?;
    let query = async |sql: &str| {
        if p.ws {
            ws(p, sql, false).await
        } else {
            http_read(&http_client(p)?, p, sql, false).await
        }
    };
    let filter = format!("db_name='{}' AND table_name='{t}'", p.db);
    match section {
        Fields => query(&format!("DESCRIBE {table}")).await,
        Tags => {
            query(&format!(
                "SELECT tag_name,tag_type,tag_value FROM information_schema.ins_tags WHERE {filter}"
            ))
            .await
        }
        Basic | Definition => {
            let db = &p.db;
            let stable=query(&format!(
                "SELECT * FROM information_schema.ins_stables WHERE db_name='{db}' AND stable_name='{t}'"
            )).await?;
            match (section, stable.rows.is_empty()) {
                (Definition, true) => query(&format!("SHOW CREATE TABLE {table}")).await,
                (Definition, false) => query(&format!("SHOW CREATE STABLE {table}")).await,
                (_, false) => Ok(stable),
                (_, true) => {
                    query(&format!(
                        "SELECT * FROM information_schema.ins_tables WHERE {filter}"
                    ))
                    .await
                }
            }
        }
        _ => unreachable!(),
    }
}

async fn collection(p: &Profile, t: &str, section: Section) -> Result<Grid> {
    use mongodb::bson::{Bson, Document, doc};
    let database = mongo_client(p)?.database(&p.db);
    let mut grid = Grid::default();
    let pretty = |v: Bson| serde_json::to_string_pretty(&v.into_relaxed_extjson());
    if section == Indexes {
        grid.cols = vec!["索引".into(), "定义".into()];
        let mut cursor = database.collection::<Document>(t).list_indexes().await?;
        while let Some(index) = cursor.try_next().await? {
            let name = index.options.as_ref().and_then(|o| o.name.clone());
            if !grid.push(vec![name, Some(pretty(mongodb::bson::to_bson(&index)?)?)]) {
                break;
            }
        }
        return Ok(grid);
    }
    let data = if section == Stats {
        let stats = database.run_command(doc! {"collStats":t}).await?;
        stats
            .into_iter()
            .filter(|(key, _)| {
                matches!(
                    key.as_str(),
                    "count"
                        | "size"
                        | "avgObjSize"
                        | "storageSize"
                        | "totalIndexSize"
                        | "nindexes"
                        | "capped"
                        | "max"
                        | "maxSize"
                )
            })
            .collect::<Document>()
    } else {
        let response = database
            .run_command(doc! {"listCollections":1,"filter":{"name":t}})
            .await?;
        let spec = response
            .get_document("cursor")?
            .get_array("firstBatch")?
            .first()
            .and_then(Bson::as_document)
            .ok_or_else(|| anyhow::anyhow!("找不到集合或没有查看权限"))?;
        match section {
            Definition => {
                grid.cols = vec!["JSON".into()];
                grid.push(vec![Some(pretty(Bson::Document(spec.clone()))?)]);
                return Ok(grid);
            }
            Basic => {
                let mut info = spec.clone();
                info.remove("options");
                info
            }
            _ => {
                let options = spec.get_document("options")?.clone();
                options
                    .into_iter()
                    .filter(|(k, _)| {
                        matches!(
                            k.as_str(),
                            "validator" | "validationLevel" | "validationAction"
                        ) == (section == Validator)
                    })
                    .collect()
            }
        }
    };
    grid.cols = vec!["属性".into(), "值".into()];
    for (key, value) in data {
        grid.push(vec![
            Some(key),
            Some(match value {
                Bson::String(s) => s,
                v => pretty(v)?,
            }),
        ]);
    }
    Ok(grid)
}
