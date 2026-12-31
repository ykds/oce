//! One typed operation per call. Never interpolate caller-provided SQL fragments.
use super::*;
use crate::config::Engine;
use mongodb::bson::{Document, doc};
use serde::Deserialize;
use std::collections::HashSet;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    CreateDatabase {
        database: String,
    },
    DropDatabase {
        database: String,
    },
    CreateTable {
        columns: Option<Vec<Column>>,
        primary_key: Option<Vec<String>>,
    },
    DropTable {},
    TruncateTable {},
    AlterTable {
        add: Option<Column>,
        drop: Option<String>,
    },
    CreateIndex {
        index: String,
        fields: Vec<String>,
        #[serde(default)]
        unique: bool,
    },
    DropIndex {
        index: String,
    },
}

enum Command {
    Sql(String),
    Mongo(Document),
}

enum Effect {
    None,
    Created(String, String),
    Dropped(String, String),
    DroppedDatabase,
}

pub(super) const TYPES_HELP: &str = "PostgreSQL 支持 INT、BIGINT、TEXT、BOOLEAN、TIMESTAMP、TIMESTAMPTZ、UUID、JSONB 等。ClickHouse 支持 Int32、UInt64、String、DateTime 等。TDengine 首列为 TIMESTAMP，另支持 INT、DOUBLE、VARCHAR(n) 等。";

fn column_type(engine: Engine, kind: &str) -> Result<String> {
    let types: &[&str] = match engine {
        Postgres => &[
            "SMALLINT",
            "INT",
            "INTEGER",
            "BIGINT",
            "REAL",
            "DOUBLE PRECISION",
            "NUMERIC",
            "BOOLEAN",
            "DATE",
            "TIMESTAMP",
            "TIMESTAMPTZ",
            "TEXT",
            "BYTEA",
            "UUID",
            "JSON",
            "JSONB",
        ],
        ClickHouse => &[
            "Int8", "Int16", "Int32", "Int64", "UInt8", "UInt16", "UInt32", "UInt64", "Float32",
            "Float64", "Bool", "String", "UUID", "Date", "DateTime",
        ],
        TDengine => &[
            "TIMESTAMP",
            "BOOL",
            "TINYINT",
            "SMALLINT",
            "INT",
            "BIGINT",
            "FLOAT",
            "DOUBLE",
        ],
        MongoDB => bail!("MongoDB 不支持 SQL 列定义"),
    };
    if let Some(t) = types.iter().find(|t| t.eq_ignore_ascii_case(kind)) {
        return Ok(t.to_string());
    }
    if let Some((name, size)) = kind.strip_suffix(')').and_then(|s| s.split_once('(')) {
        let name = name.to_ascii_uppercase();
        if (name == "VARCHAR" && matches!(engine, Postgres | TDengine)
            || name == "NCHAR" && engine == TDengine)
            && let Ok(n @ 1..) = size.parse::<u32>()
        {
            return Ok(format!("{name}({n})"));
        }
    }
    bail!("不支持该列类型。{TYPES_HELP}")
}

fn ident(engine: Engine, s: &str) -> Result<String> {
    // PostgreSQL silently truncates longer names, which could target a different object.
    ensure!(
        query::valid(s) && (engine != Postgres || s.len() <= 63),
        "无效或过长的标识符"
    );
    Ok(match engine {
        Postgres => crate::sql::quote(s),
        MongoDB => s.to_owned(),
        _ => format!("`{s}`"),
    })
}

fn names(engine: Engine, fields: &[String]) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    ensure!(
        !fields.is_empty() && fields.iter().all(|f| seen.insert(f)),
        "字段列表不能为空或重复"
    );
    fields.iter().map(|f| ident(engine, f)).collect()
}

impl Column {
    fn definition(&self, engine: Engine) -> Result<String> {
        Ok(format!(
            "{} {}",
            ident(engine, &self.name)?,
            column_type(engine, &self.kind)?
        ))
    }
}

fn create_table(
    engine: Engine,
    target: &str,
    columns: Vec<Column>,
    primary_key: Option<Vec<String>>,
) -> Result<String> {
    ensure!(
        (1..=write::MAX_BATCH).contains(&columns.len()),
        "建表需要 1 到 100 列"
    );
    let mut seen = HashSet::new();
    ensure!(columns.iter().all(|c| seen.insert(&c.name)), "列名重复");
    if engine == TDengine {
        ensure!(
            primary_key.is_none() && columns[0].kind.eq_ignore_ascii_case("TIMESTAMP"),
            "TDengine 首列必须为 TIMESTAMP，不接受 primary_key"
        );
    }
    let mut defs = columns
        .iter()
        .map(|c| c.definition(engine))
        .collect::<Result<Vec<_>>>()?;
    let mut order = "tuple()".to_owned();
    if let Some(keys) = primary_key {
        ensure!(keys.iter().all(|k| seen.contains(k)), "主键必须来自建表列");
        let keys = names(engine, &keys)?.join(", ");
        if engine == Postgres {
            defs.push(format!("PRIMARY KEY ({keys})"));
        } else {
            order = format!("({keys})");
        }
    }
    let mut sql = format!("CREATE TABLE {target} ({})", defs.join(", "));
    if engine == ClickHouse {
        sql.push_str(&format!(" ENGINE = MergeTree ORDER BY {order}"));
    }
    Ok(sql)
}

#[derive(Clone, Copy)]
enum Scope {
    Database,
    Structure,
}
impl Scope {
    fn check(self, p: Permissions) -> Result<()> {
        match self {
            Self::Database => ensure!(p.database(), "创建和删除数据库未授权"),
            Self::Structure => ensure!(p.ddl, "修改结构未授权"),
        }
        Ok(())
    }
}
fn prepare(w: &Worker, mut params: Value) -> Result<(Effect, Command, Scope)> {
    use Action::*;
    let engine = w.p.engine;
    let id = |s: &str| ident(engine, s);
    let args = params
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("DDL 参数应为对象"))?;
    let table = args.remove("table");
    let schema = args.remove("schema");
    let op: Action = serde_json::from_value(params)
        .map_err(|_| anyhow::anyhow!("DDL 操作或参数无效，请核对 action 与所需字段"))?;
    let database_op = matches!(op, CreateDatabase { .. } | DropDatabase { .. });
    let scope = if database_op {
        Scope::Database
    } else {
        Scope::Structure
    };
    scope.check(w.policy.current())?;
    let standalone_index = matches!(op, DropIndex { .. }) && matches!(engine, Postgres | TDengine);
    ensure!(
        table.is_some() == (!database_op && !standalone_index),
        "请核对 table，库操作及 PostgreSQL、TDengine 删索引不传表名"
    );
    ensure!(!database_op || schema.is_none(), "库操作不接受 schema");
    let schema = match schema {
        Some(Value::String(s)) => s,
        None => String::new(),
        _ => bail!("schema 应为字符串"),
    };
    let mut schema = if schema.is_empty() {
        w.default_schema().to_owned()
    } else {
        schema
    };
    if !database_op {
        match engine {
            Postgres => {
                id(&schema)?;
                ensure!(
                    !schema.starts_with("pg_") && schema != "information_schema",
                    "禁止修改系统 schema"
                );
            }
            ClickHouse => ensure!(schema == w.p.db, "只能操作当前库"),
            _ => ensure!(schema.is_empty(), "此引擎不支持 schema"),
        }
    }
    let mut effect = Effect::None;
    let target = if let Some(table) = table {
        let Value::String(t) = table else {
            bail!("table 应为字符串")
        };
        let quoted = id(&t)?;
        if matches!(op, CreateTable { .. }) {
            ensure!(
                !w.objects.iter().any(|(s, name)| s == &schema && name == &t),
                "表已在当前目录中"
            );
            effect = Effect::Created(schema.clone(), t);
        } else {
            w.resolve(&mut schema, &t)?;
            if matches!(op, DropTable { .. }) {
                effect = Effect::Dropped(schema.clone(), t);
            }
        }
        if engine == Postgres {
            format!("{}.{quoted}", id(&schema)?)
        } else {
            quoted
        }
    } else {
        String::new()
    };

    let sql = match op {
        CreateDatabase { database } => {
            ensure!(engine != MongoDB, "MongoDB 不能单独创建空库");
            format!("CREATE DATABASE {}", id(&database)?)
        }
        DropDatabase { database } => {
            ensure!(database == w.p.db, "只能删除当前共享库，须传入完整库名");
            let lower = database.to_ascii_lowercase();
            let system = match engine {
                Postgres => matches!(lower.as_str(), "postgres" | "template0" | "template1"),
                MongoDB => matches!(lower.as_str(), "admin" | "config" | "local"),
                ClickHouse => matches!(lower.as_str(), "system" | "information_schema"),
                TDengine => matches!(lower.as_str(), "information_schema" | "performance_schema"),
            };
            ensure!(!system, "禁止删除系统库");
            effect = Effect::DroppedDatabase;
            if engine == MongoDB {
                return Ok((effect, Command::Mongo(doc! {"dropDatabase":1}), scope));
            }
            format!("DROP DATABASE {}", id(&database)?)
        }
        CreateTable {
            columns,
            primary_key,
        } => {
            if engine == MongoDB {
                ensure!(
                    columns.is_none() && primary_key.is_none(),
                    "MongoDB 建集合不接受列定义或主键"
                );
                return Ok((effect, Command::Mongo(doc! {"create":target}), scope));
            }
            create_table(engine, &target, columns.unwrap_or_default(), primary_key)?
        }
        DropTable {} => {
            if engine == MongoDB {
                return Ok((effect, Command::Mongo(doc! {"drop":target}), scope));
            }
            format!("DROP TABLE {target}")
        }
        TruncateTable {} => {
            ensure!(
                matches!(engine, Postgres | ClickHouse),
                "仅 PostgreSQL 和 ClickHouse 支持清空表"
            );
            format!("TRUNCATE TABLE {target}")
        }
        AlterTable { add, drop } => {
            ensure!(engine != MongoDB, "MongoDB 集合不支持增删列");
            match (add, drop) {
                (Some(c), None) => {
                    format!("ALTER TABLE {target} ADD COLUMN {}", c.definition(engine)?)
                }
                (None, Some(name)) => format!("ALTER TABLE {target} DROP COLUMN {}", id(&name)?),
                _ => bail!("改表必须指定 add 或 drop 其中一项"),
            }
        }
        CreateIndex {
            index,
            fields,
            unique,
        } => {
            let index = id(&index)?;
            let fields = names(engine, &fields)?;
            if engine == MongoDB {
                let keys: Document = fields.into_iter().map(|k| (k, 1.into())).collect();
                return Ok((
                    effect,
                    Command::Mongo(
                        doc! {"createIndexes":target,"indexes":[{"key":keys,"name":index,"unique":unique}]},
                    ),
                    scope,
                ));
            }
            ensure!(
                engine == Postgres || (!unique && fields.len() == 1),
                "此引擎仅支持单字段非唯一索引"
            );
            if engine == ClickHouse {
                format!(
                    "ALTER TABLE {target} ADD INDEX {index} {} TYPE minmax GRANULARITY 1",
                    fields[0]
                )
            } else {
                let prefix = if unique { "UNIQUE " } else { "" };
                format!(
                    "CREATE {prefix}INDEX {index} ON {target} ({})",
                    fields.join(", ")
                )
            }
        }
        DropIndex { index } => {
            let index = id(&index)?;
            match engine {
                MongoDB => {
                    return Ok((
                        effect,
                        Command::Mongo(doc! {"dropIndexes":target,"index":index}),
                        scope,
                    ));
                }
                Postgres => format!("DROP INDEX {}.{index}", id(&schema)?),
                TDengine => format!("DROP INDEX {index}"),
                ClickHouse => format!("ALTER TABLE {target} DROP INDEX {index}"),
            }
        }
    };
    Ok((effect, Command::Sql(sql), scope))
}

impl Command {
    async fn execute(self, client: &query::Client, p: &Profile) -> Result<()> {
        use query::Client;
        match (self, client) {
            (Self::Mongo(doc), Client::Mongo(c)) => {
                use mongodb::options::{ReadPreference, SelectionCriteria};
                let reply = c
                    .database(&p.db)
                    .run_command(doc)
                    .selection_criteria(SelectionCriteria::ReadPreference(ReadPreference::Primary))
                    .await?;
                ensure!(
                    !reply.contains_key("writeConcernError"),
                    "MongoDB 写入未确认"
                );
            }
            (Self::Sql(sql), Client::Pg(c, _)) => {
                c.execute(sql.as_str(), &[]).await?;
            }
            (Self::Sql(sql), Client::Ws(c)) => {
                use taos::AsyncQueryable;
                c.exec(sql).await?;
            }
            (Self::Sql(sql), Client::Http(c)) => {
                crate::db::http_read(c, p, &sql, false).await?;
            }
            _ => bail!("DDL 引擎不匹配"),
        }
        Ok(())
    }
}

impl Worker {
    pub(super) async fn ddl(&mut self, params: Value) -> Result<Value> {
        let (effect, command, scope) = prepare(self, params)?;
        let mut maintenance;
        let p = if matches!(effect, Effect::DroppedDatabase) && self.p.engine == Postgres {
            // DROP DATABASE cannot run in the target database. Never force other users off.
            self.driver = None;
            maintenance = self.p.clone();
            maintenance.db = "postgres".into();
            &maintenance
        } else {
            &self.p
        };
        let pg;
        let client = if p.engine == Postgres {
            let (c, g) = crate::db::pg_connect(p, false)
                .await
                .map_err(|_| anyhow::anyhow!("无法连接可写节点"))?;
            pg = query::Client::Pg(c, g);
            &pg
        } else {
            query::Client::get(p, &mut self.driver)
                .await
                .map_err(|_| anyhow::anyhow!("无法建立数据库连接"))?
        };
        scope.check(self.policy.current())?;
        self.fields = Default::default();
        if command.execute(client, p).await.is_err() {
            self.driver = None;
            bail!("DDL 未确认，请核实对象、账号权限及版本支持，避免重复提交");
        }
        match effect {
            Effect::Created(s, t) => self.objects.push((s, t)),
            Effect::Dropped(s, t) => self
                .objects
                .retain(|(schema, table)| *schema != s || *table != t),
            Effect::DroppedDatabase => {
                self.objects.clear();
                self.driver = None;
                self.p.db.clear();
            }
            Effect::None => {}
        }
        Ok(json!({"submitted":true}))
    }
}
