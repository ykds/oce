use super::*;
use serde::{Deserialize, Serialize};
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub connections: bool,
    pub tables: bool,
    pub describe: bool,
    pub query: bool,
    pub batch: bool,
    pub insert: bool,
    pub update: bool,
    pub delete: bool,
    #[serde(default)]
    pub ddl: bool,
    // The legacy structured DDL bit also granted create/drop database. Missing
    // means inherit that bit, while an explicit null must fail closed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "database_flag"
    )]
    pub(crate) database: Option<bool>,
    #[serde(default)]
    pub sql_query: bool,
    #[serde(default)]
    pub sql_dml: bool,
    #[serde(default)]
    pub sql_ddl: bool,
    #[serde(default)]
    pub sql_dcl: bool,
    #[serde(default)]
    pub mongo_query: bool,
    #[serde(default)]
    pub mongo_write: bool,
    #[serde(default)]
    pub mongo_ddl: bool,
}
impl Default for Permissions {
    fn default() -> Self {
        Self {
            connections: true,
            tables: true,
            describe: true,
            query: true,
            batch: true,
            insert: false,
            update: false,
            delete: false,
            ddl: false,
            database: None,
            sql_query: false,
            sql_dml: false,
            sql_ddl: false,
            sql_dcl: false,
            mongo_query: false,
            mongo_write: false,
            mongo_ddl: false,
        }
    }
}
fn database_flag<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Group {
    Read,
    Write,
    Structure,
    Database,
    Access,
}
impl Group {
    pub const ALL: [Self; 5] = [
        Self::Read,
        Self::Write,
        Self::Structure,
        Self::Database,
        Self::Access,
    ];
    pub fn parts(self, p: Permissions) -> Vec<(&'static str, bool)> {
        match self {
            Self::Read => vec![
                ("连接列表", p.connections),
                ("表目录", p.tables),
                ("字段详情", p.describe),
                ("结构化查询与收藏", p.query),
                ("批量查询", p.query && p.batch),
                ("原生 SQL 查询", p.sql_query),
                ("MongoDB 查询与聚合", p.mongo_query),
            ],
            Self::Write => vec![
                ("结构化新增", p.insert),
                ("结构化更新", p.update),
                ("结构化删除", p.delete),
                ("原生 SQL 增删改", p.sql_dml),
                ("MongoDB 增删改", p.mongo_write),
            ],
            Self::Structure => vec![
                ("结构化表、集合与索引操作", p.ddl),
                ("原生 SQL 结构变更", p.sql_ddl),
                ("MongoDB 集合与索引", p.mongo_ddl),
            ],
            Self::Database => vec![("创建和删除数据库", p.database())],
            Self::Access => vec![("PostgreSQL 表授权", p.sql_dcl)],
        }
    }
    // None denotes an existing mixture of grants. Merely displaying it must
    // never convert "any" to "all".
    pub fn state(self, p: Permissions) -> Option<bool> {
        let flags = self.parts(p);
        let first = flags[0].1;
        flags.iter().all(|v| v.1 == first).then_some(first)
    }
    pub fn expands(self, old: Permissions, new: Permissions) -> bool {
        self.parts(old)
            .iter()
            .zip(self.parts(new))
            .any(|(a, b)| !a.1 && b.1)
    }
    pub fn set(self, p: &mut Permissions, on: bool) {
        match self {
            Self::Read => {
                p.connections = on;
                p.tables = on;
                p.describe = on;
                p.query = on;
                p.batch = on;
                p.sql_query = on;
                p.mongo_query = on;
            }
            Self::Write => {
                p.insert = on;
                p.update = on;
                p.delete = on;
                p.sql_dml = on;
                p.mongo_write = on;
            }
            Self::Structure => {
                p.database = Some(p.database());
                p.ddl = on;
                p.sql_ddl = on;
                p.mongo_ddl = on;
            }
            Self::Database => p.database = Some(on),
            Self::Access => p.sql_dcl = on,
        }
    }
}
impl Permissions {
    pub fn database(self) -> bool {
        self.database.unwrap_or(self.ddl)
    }
    pub fn read_only() -> Self {
        let mut p = Self::default();
        Group::Read.set(&mut p, true);
        p
    }
    pub fn writable(self) -> bool {
        self.insert
            || self.update
            || self.delete
            || self.ddl
            || self.database()
            || self.sql_writable()
            || self.mongo_writable()
    }
    pub(super) fn mongo_writable(self) -> bool {
        self.mongo_write || self.mongo_ddl
    }
    pub(super) fn sql_writable(self) -> bool {
        self.sql_dml || self.sql_ddl || self.sql_dcl
    }
    pub fn allows(self, name: &str) -> bool {
        match name {
            "oce_connections" => self.connections,
            "oce_tables" => self.tables,
            "oce_describe" => self.describe,
            "oce_query" | "oce_favorites" | "oce_run_favorite" => self.query,
            "oce_batch" => self.query && self.batch,
            "oce_insert" | "oce_insert_many" => self.insert,
            "oce_update" | "oce_update_many" => self.update,
            "oce_delete" | "oce_delete_many" => self.delete,
            "oce_ddl" => self.ddl || self.database(),
            "oce_mongo" => self.mongo_query || self.mongo_writable(),
            "oce_sql" => self.sql_query || self.sql_writable(),
            _ => false,
        }
    }
    fn file() -> std::path::PathBuf {
        config::file().with_file_name("mcp-permissions.json")
    }
    pub(super) fn load() -> Self {
        match fs::read(Self::file()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            result => result
                .ok()
                .and_then(|v| serde_json::from_slice(&v).ok())
                .unwrap_or(Self {
                    connections: false,
                    tables: false,
                    describe: false,
                    query: false,
                    batch: false,
                    ..Default::default()
                }),
        }
    }
}
#[derive(Clone)]
pub(super) struct Policy(Arc<RwLock<Permissions>>);
impl Default for Policy {
    fn default() -> Self {
        Self(Arc::new(RwLock::new(Permissions::load())))
    }
}
impl Policy {
    pub(super) fn current(&self) -> Permissions {
        *self.0.read().unwrap()
    }
    pub(super) fn check(&self, name: &str) -> Result<()> {
        ensure!(
            self.0.read().unwrap().allows(name),
            "此操作未授权，请在 OCE 设置的 MCP 权限中检查"
        );
        Ok(())
    }
}
impl Bridge {
    pub fn permissions(&self) -> Permissions {
        self.policy.current()
    }
    pub fn save_permissions(&self, mut settings: Permissions) -> Result<()> {
        settings.database = Some(settings.database());
        use std::os::unix::fs::DirBuilderExt;
        let path = Permissions::file();
        let dir = path.parent().unwrap();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        ensure!(!dir.is_symlink(), "配置目录异常");
        config::atomic_write(&path, &serde_json::to_vec(&settings)?)?;
        *self.policy.0.write().unwrap() = settings;
        Ok(())
    }
}
#[test]
fn grants_are_independent_and_default_to_reads() {
    let mut p = Permissions::default();
    for name in ["connections", "tables", "describe", "query", "batch"] {
        assert!(p.allows(&format!("oce_{name}")));
    }
    for name in ["insert", "update", "delete", "unknown"] {
        assert!(!p.allows(&format!("oce_{name}")));
    }
    p.query = false;
    p.insert = true;
    assert!(p.allows("oce_insert") && !p.allows("oce_update") && !p.allows("oce_delete"));
    assert!(!p.allows("oce_query") && !p.allows("oce_batch"));
    assert!(serde_json::from_str::<Permissions>(r#"{"insert":true}"#).is_err());
}

#[cfg(test)]
impl Policy {
    pub(super) fn for_tests(settings: Permissions) -> Self {
        Self(Arc::new(RwLock::new(settings)))
    }
}

#[cfg(test)]
mod grouped {
    use super::*;

    #[test]
    fn legacy_partial_groups_survive_unrelated_changes() {
        let mut p:Permissions=serde_json::from_value(json!({"connections":true,"tables":true,"describe":false,"query":true,"batch":false,"insert":true,"update":false,"delete":false,"ddl":true})).unwrap();
        assert!(p.database() && p.ddl);
        for g in [Group::Read, Group::Write, Group::Structure] {
            assert_eq!(g.state(p), None);
        }
        Group::Structure.set(&mut p, false);
        let p: Permissions = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(p.database() && !p.ddl);
        assert!(p.insert && !p.update && !p.delete && !p.describe && !p.batch);
        assert!(!p.allows("oce_sql") && !p.allows("oce_mongo"));
        let mut p = Permissions::default();
        assert!(!p.sql_query && !p.mongo_query);
        Group::Structure.set(&mut p, true);
        assert!(!p.database() && p.ddl && p.sql_ddl && p.mongo_ddl);
        assert!(!p.sql_query && !p.mongo_query);
        assert!(Group::Read.expands(p, Permissions::read_only()));
        let mut invalid = serde_json::to_value(p).unwrap();
        invalid["database"] = Value::Null;
        assert!(serde_json::from_value::<Permissions>(invalid).is_err());
    }

    #[test]
    fn all_32_combinations_keep_channels_in_sync() {
        for mask in 0..32 {
            let mut p = Permissions::default();
            for (i, g) in Group::ALL.into_iter().enumerate() {
                g.set(&mut p, mask & (1 << i) != 0);
            }
            let p: Permissions = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
            for (i, g) in Group::ALL.into_iter().enumerate() {
                assert_eq!(g.state(p), Some(mask & (1 << i) != 0));
            }
            let r = mask & 1 != 0;
            let w = mask & 2 != 0;
            let s = mask & 4 != 0;
            for t in [
                "connections",
                "tables",
                "describe",
                "query",
                "batch",
                "favorites",
                "run_favorite",
            ] {
                assert_eq!(p.allows(&format!("oce_{t}")), r);
            }
            for t in [
                "insert",
                "update",
                "delete",
                "insert_many",
                "update_many",
                "delete_many",
            ] {
                assert_eq!(p.allows(&format!("oce_{t}")), w);
            }
            assert_eq!((p.sql_query, p.mongo_query), (r, r));
            assert_eq!((p.sql_dml, p.mongo_write), (w, w));
            assert_eq!((p.ddl, p.sql_ddl, p.mongo_ddl), (s, s, s));
            assert_eq!(p.database(), mask & 8 != 0);
            assert_eq!(p.sql_dcl, mask & 16 != 0);
            assert_eq!(p.allows("oce_ddl"), s || p.database());
            assert_eq!(p.writable(), mask & 30 != 0);
        }
    }
}
