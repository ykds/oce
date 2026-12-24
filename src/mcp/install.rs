//! User-level MCP registration, shared by settings and the confirmed uninstaller.
mod agents;
mod json;
mod protection;
pub use agents::{Agent, Target, registered, scan};
use anyhow::{Result, bail, ensure};
pub use protection::LegacyGuard;
use std::{
    fs,
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, Item, Table, value};

#[derive(Debug, PartialEq, Clone)]
pub enum Status {
    Available,
    Installed,
    Disabled,
    Moved(String),
    Conflict,
}

fn read(path: &Path) -> Result<String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Ok(meta) if meta.is_file() => Ok(fs::read_to_string(path)?),
        Ok(_) => bail!("配置不是普通文件，请在客户端中管理"),
        Err(e) => Err(e.into()),
    }
}
fn parse(s: &str) -> Result<DocumentMut> {
    // TOML errors can include the source line, which may contain credentials.
    s.parse()
        .map_err(|_| anyhow::anyhow!("无法解析 Codex 配置，请检查 config.toml"))
}
fn status(doc: &DocumentMut, exe: &Path) -> Status {
    let Some(group) = doc.get("mcp_servers") else {
        return Status::Available;
    };
    let Some(servers) = group.as_table() else {
        return Status::Conflict;
    };
    let Some(entry) = servers.get("oce") else {
        return Status::Available;
    };
    let Some(server) = entry.as_table() else {
        return Status::Conflict;
    };
    let Some(cmd) = server.get("command").and_then(Item::as_str) else {
        return Status::Conflict;
    };
    if server.contains_key("url")
        || !server
            .get("args")
            .and_then(Item::as_array)
            .is_some_and(|args| {
                args.len() == 1 && args.get(0).and_then(|v| v.as_str()) == Some("--mcp")
            })
    {
        return Status::Conflict;
    }
    command_status(
        cmd,
        exe,
        server.get("enabled").and_then(Item::as_bool) == Some(false),
    )
}
fn command_status(cmd: &str, exe: &Path, disabled: bool) -> Status {
    let old = Path::new(cmd);
    if old == exe {
        if disabled {
            Status::Disabled
        } else {
            Status::Installed
        }
    } else if cfg!(target_os = "windows")
        && old.is_absolute()
        && old
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("oce.exe"))
    {
        Status::Moved(cmd.to_owned())
    } else if cfg!(target_os = "macos")
        && old.is_absolute()
        && old.ends_with("Contents/MacOS/oce")
        && old
            .ancestors()
            .nth(3)
            .and_then(Path::extension)
            .is_some_and(|v| v == "app")
    {
        Status::Moved(cmd.to_owned())
    } else {
        Status::Conflict
    }
}
pub struct Registration {
    agent: Agent,
    file: PathBuf,
    exe: PathBuf,
    pub state: Status,
}
fn inspect(agent: Agent, raw: &str, exe: &Path) -> Result<Status> {
    if agent == Agent::Codex {
        Ok(status(&parse(raw)?, exe))
    } else {
        Ok(json::process(agent, raw, exe, None)?.0)
    }
}
impl Registration {
    fn at(agent: Agent, file: PathBuf, exe: PathBuf) -> Result<Self> {
        let state = inspect(agent, &read(&file)?, &exe)?;
        Ok(Self {
            agent,
            file,
            exe,
            state,
        })
    }
    fn toml(&self, original: &str, remove: bool, cmd: &str) -> Result<String> {
        let mut doc = parse(original)?;
        if remove {
            doc["mcp_servers"].as_table_mut().unwrap().remove("oce");
        } else {
            if self.state == Status::Available {
                if !doc.contains_key("mcp_servers") {
                    let mut t = Table::new();
                    t.set_implicit(true);
                    doc["mcp_servers"] = Item::Table(t);
                }
                let mut entry = Table::new();
                let mut args = Array::new();
                args.push("--mcp");
                entry["command"] = value(cmd);
                entry["args"] = value(args);
                doc["mcp_servers"]["oce"] = Item::Table(entry);
            } else {
                let entry = &mut doc["mcp_servers"]["oce"];
                entry["command"] = value(cmd);
                if entry.get("enabled").and_then(Item::as_bool) == Some(false) {
                    entry["enabled"] = value(true);
                }
            }
        }
        Ok(doc.to_string())
    }
    pub fn apply(&mut self, remove: bool) -> Result<()> {
        let original = read(&self.file)?;
        ensure!(
            inspect(self.agent, &original, &self.exe)? == self.state,
            "注册状态已变更，请刷新"
        );
        let cmd = self
            .exe
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("应用路径无效"))?;
        if remove {
            ensure!(
                matches!(self.state, Status::Installed | Status::Disabled),
                "仅能卸载当前副本的注册"
            );
        } else {
            ensure!(
                matches!(
                    self.state,
                    Status::Available | Status::Moved(_) | Status::Disabled
                ),
                "同名服务已存在"
            );
            ensure!(
                !cmd.contains("/AppTranslocation/") && !cmd.starts_with("/Volumes/OCE/"),
                "请先从「应用程序」打开 OCE"
            );
        }
        let output = if self.agent == Agent::Codex {
            self.toml(&original, remove, cmd)?
        } else {
            json::process(self.agent, &original, &self.exe, Some(remove))?.1
        };
        let expected = if remove {
            Status::Available
        } else {
            Status::Installed
        };
        ensure!(
            inspect(self.agent, &output, &self.exe)? == expected,
            "配置验证失败，未写入"
        );
        crate::config::create_dir(self.file.parent().unwrap())?;
        ensure!(read(&self.file)? == original, "配置已变更，请重新打开设置");
        crate::config::atomic_write(&self.file, output.as_bytes())?;
        self.state = expected;
        Ok(())
    }
}
pub fn remove_current() -> Result<()> {
    let mut failed = Vec::new();
    let home = agents::home()?;
    let exe = std::env::current_exe()?;
    for agent in agents::ALL.into_iter().chain(agents::LEGACY) {
        let result = Registration::at(agent, agent.config(&home), exe.clone()).and_then(|mut r| {
            if matches!(r.state, Status::Installed | Status::Disabled) {
                r.apply(true)?;
            }
            if agents::ALL.contains(&agent) && matches!(r.state, Status::Available) {
                LegacyGuard::new(agent)?.restore()?;
            }
            Ok(())
        });
        if result.is_err() {
            failed.push(agent.name())
        }
    }
    ensure!(failed.is_empty(), "请检查 {} 的配置", failed.join("、"));
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn register_relocate_and_remove_only_owned_entry() -> Result<()> {
        let root = std::env::temp_dir().join(format!("oce-registration-{}", std::process::id()));
        let path = root.join("config.toml");
        let at = |app: &str| {
            Registration::at(
                Agent::Codex,
                path.clone(),
                if cfg!(target_os = "windows") {
                    PathBuf::from(format!("C:/中文 工具/{app}/oce.exe"))
                } else {
                    PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/oce"))
                },
            )
        };
        let mut current = at("OCE")?;
        current.apply(false)?;
        assert_eq!(at("OCE")?.state, Status::Installed);
        current.apply(true)?;
        assert!(read(&path)?.trim().is_empty());
        for permissions in [
            "sandbox_mode = 'workspace-write'\napproval_policy = 'on-request'\n",
            "default_permissions = 'team'\n[permissions.team]\nextends = ':workspace'\n",
            "default_permissions = 'team'\n[permissions.team.filesystem]\n'/custom' = 'deny'\n",
        ] {
            fs::write(&path, permissions)?;
            let mut registration = at("OCE")?;
            registration.apply(false)?;
            let mut doc = parse(&read(&path)?)?;
            assert!(doc.remove("mcp_servers").is_some());
            assert_eq!(doc.to_string(), permissions);
            registration.apply(true)?;
            assert_eq!(read(&path)?.trim_end(), permissions.trim_end());
        }
        let other = "# preserved\n[mcp_servers.other]\ncommand = 'other'\n";
        fs::write(&path, other)?;
        current.apply(false)?;
        let mut moved = at("New OCE")?;
        assert!(matches!(moved.state, Status::Moved(_)));
        assert!(moved.apply(true).is_err());
        moved.apply(false)?;
        assert!(current.apply(true).is_err());
        moved.apply(true)?;
        assert!(read(&path)?.starts_with(other));
        for original in [
            "[mcp_servers.oce]\ncommand='other'\nargs=['--mcp']",
            "[bad config",
        ] {
            fs::write(&path, original)?;
            if let Ok(mut r) = at("OCE") {
                assert_eq!(r.state, Status::Conflict);
                assert!(r.apply(false).is_err());
                assert!(r.apply(true).is_err());
            }
            assert_eq!(read(&path)?, original);
        }
        fs::remove_file(path)?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
