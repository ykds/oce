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
        }
    }
}
impl Permissions {
    pub fn writable(self) -> bool {
        self.insert || self.update || self.delete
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
    pub fn save_permissions(&self, settings: Permissions) -> Result<()> {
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
