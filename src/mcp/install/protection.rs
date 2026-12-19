//! Protect the whole private OCE directory. Keep only ownership metadata locally,
//! never a backup of an agent's settings (they may contain credentials).
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const PROFILE: &str = "oce-protected";
#[derive(Default, Serialize, Deserialize)]
struct Owned {
    file: PathBuf,
    added: Vec<String>,
    previous: Option<String>,
    legacy: bool,
    #[serde(default)]
    created: bool,
    #[serde(default)]
    codex_rules: std::collections::BTreeMap<String, bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Coverage {
    Configured,
    Partial,
    Unavailable,
}
#[derive(Clone, Copy)]
pub struct GuardStatus {
    pub pending: bool,
    pub migration: bool,
    pub coverage: Coverage,
}
impl Owned {
    fn workspace_profile(&self) -> bool {
        self.legacy && self.previous.as_deref() == Some("workspace-write")
    }

    fn migration(&self) -> bool {
        self.added.iter().any(|v| {
            v.starts_with(".permissions.deny=\"Edit(")
                || (v == PROFILE && !self.workspace_profile())
                || matches!(
                    v.as_str(),
                    ".sandbox.enabled"
                        | ".sandbox.allowUnsandboxedCommands"
                        | ".sandbox.autoAllowBashIfSandboxed"
                        | ".enableTerminalSandbox"
                )
        })
    }
}
pub struct Guard {
    agent: Agent,
    file: PathBuf,
    dir: PathBuf,
    record: PathBuf,
}
impl Guard {
    pub fn new(agent: Agent) -> Result<Self> {
        let home = agents::home()?;
        let dir = std::path::absolute(crate::config::file())?
            .parent()
            .unwrap()
            .to_owned();
        let (file, name) = match agent {
            Agent::Codex => (agent.config(&home), "guard-codex.json"),
            Agent::ClaudeCode => (
                Agent::custom(&home, "CLAUDE_CONFIG_DIR", ".claude").join("settings.json"),
                "guard-claude.json",
            ),
            Agent::AgyCli => (
                home.join(".gemini/antigravity-cli/settings.json"),
                "guard-agy.json",
            ),
            _ => bail!("不支持该客户端"),
        };
        Ok(Self {
            agent,
            file,
            record: dir.join(name),
            dir,
        })
    }

    fn edit(&self, raw: &str, owned: &mut Owned, remove: bool) -> Result<(String, Coverage)> {
        let dir = self
            .dir
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("目录编码不支持"))?;
        #[cfg(target_os = "windows")]
        let normalized = dir.replace('\\', "/");
        #[cfg(target_os = "windows")]
        let dir = normalized.as_str();
        ensure!(
            !dir.contains(['*', '?', '[', ']', '(', ')', '{', '}', '\\', '\n', '\r']),
            "目录含权限规则特殊字符"
        );
        if self.agent == Agent::Codex {
            codex(raw, dir, owned, remove)
        } else {
            let output = settings(self.agent, raw, dir, owned, remove)?;
            let doc: Value = serde_json::from_str(if output.trim().is_empty() {
                "{}"
            } else {
                &output
            })?;
            let enabled = if self.agent == Agent::ClaudeCode {
                doc["sandbox"]["enabled"] == true
                    && doc["sandbox"]["allowUnsandboxedCommands"] == false
            } else {
                doc["enableTerminalSandbox"] == true
            };
            Ok((
                output,
                if enabled {
                    Coverage::Configured
                } else {
                    Coverage::Partial
                },
            ))
        }
    }

    fn ownership(&self) -> Result<Owned> {
        let data = read(&self.record)?;
        if data.is_empty() {
            return Ok(Owned {
                file: self.file.clone(),
                created: !self.file.try_exists()?,
                ..Default::default()
            });
        }
        let owned: Owned =
            serde_json::from_str(&data).map_err(|_| anyhow::anyhow!("保护记录异常"))?;
        ensure!(
            owned.file == self.file,
            "客户端配置路径已变更，请检查原配置"
        );
        Ok(owned)
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    pub fn status(&self) -> Result<GuardStatus> {
        let raw = read(&self.file)?;
        let mut owned = self.ownership()?;
        let migration = owned.migration();
        let (output, coverage) = self.edit(&raw, &mut owned, false)?;
        Ok(GuardStatus {
            pending: output != raw || migration,
            coverage,
            migration,
        })
    }

    pub fn apply(&self, remove: bool) -> Result<()> {
        if remove && !self.record.try_exists()? {
            return Ok(());
        }
        ensure!(!self.dir.is_symlink(), "OCE 数据目录异常");
        let mut owned = self.ownership()?;
        let raw = read(&self.file)?;
        let migration = owned.migration();
        let (output, _) = self.edit(&raw, &mut owned, remove)?;
        if output != raw {
            for dir in [&self.dir as &Path, self.file.parent().unwrap()] {
                if dir == self.dir {
                    crate::config::private_dir(dir)?;
                } else {
                    crate::config::create_dir(dir)?;
                }
                ensure!(!dir.is_symlink(), "配置目录为符号链接，请手动管理");
            }
            ensure!(read(&self.file)? == raw, "配置已变更，请重新检测");
            if !remove {
                ensure!(
                    self.edit(&output, &mut owned, false)?.0 == output,
                    "保护规则校验失败"
                );
                if !migration {
                    crate::config::atomic_write(&self.record, &serde_json::to_vec(&owned)?)?;
                }
            }
            ensure!(read(&self.file)? == raw, "配置已变更，请重新检测");
            if remove && owned.created && (output.trim().is_empty() || output.trim() == "{}") {
                fs::remove_file(&self.file)?;
            } else {
                crate::config::atomic_write(&self.file, output.as_bytes())?;
            }
        }
        if migration && !remove {
            crate::config::atomic_write(&self.record, &serde_json::to_vec(&owned)?)?;
        }
        if remove {
            fs::remove_file(&self.record)?;
        }
        Ok(())
    }
}

// The legacy sandbox selector takes precedence over permission profiles.
// Convert only plain workspace-write; custom sandbox options have no safe generic mapping.
fn codex(raw: &str, dir: &str, owned: &mut Owned, remove: bool) -> Result<(String, Coverage)> {
    let mut doc = parse(raw)?;
    let owns_profile = owned.added.iter().any(|v| v == PROFILE);
    let restoring = owns_profile && (remove || !owned.workspace_profile());
    if restoring {
        restore_previous(&mut doc, dir, owned)?;
        owned.added.retain(|v| v != PROFILE);
        owned.legacy = false;
        owned.previous = None;
    }
    let unchanged = if restoring {
        doc.to_string()
    } else {
        raw.to_owned()
    };
    if remove {
        let mut changed = false;
        for (name, created) in &owned.codex_rules {
            let Some(table) = doc
                .get_mut("permissions")
                .and_then(|p| p.get_mut(name))
                .and_then(Item::as_table_mut)
            else {
                continue;
            };
            let Some(files) = table.get_mut("filesystem").and_then(Item::as_table_mut) else {
                continue;
            };
            if files.get(dir).and_then(Item::as_str) == Some("deny") {
                changed = true;
                files.remove(dir);
                if *created && files.is_empty() {
                    table.remove("filesystem");
                }
            }
        }
        return Ok((
            if changed { doc.to_string() } else { unchanged },
            Coverage::Unavailable,
        ));
    }
    if doc.get("sandbox_mode").and_then(Item::as_str) == Some("workspace-write")
        && !doc.contains_key("sandbox_workspace_write")
        && !doc.contains_key("default_permissions")
        && doc
            .get("permissions")
            .is_none_or(|p| p.as_table().is_some_and(|t| !t.contains_key(PROFILE)))
    {
        replace_selector(&mut doc, "sandbox_mode", "default_permissions", PROFILE);
        if !doc.contains_key("permissions") {
            let mut table = Table::new();
            table.set_implicit(true);
            doc["permissions"] = Item::Table(table);
        }
        let mut profile = Table::new();
        profile["extends"] = value(":workspace");
        profile["filesystem"] = Item::Table(Table::new());
        profile["filesystem"][dir] = value("deny");
        doc["permissions"][PROFILE] = Item::Table(profile);
        if !owns_profile || restoring {
            owned.added.push(PROFILE.to_owned());
        }
        owned.legacy = true;
        owned.previous = Some("workspace-write".into());
        return Ok((doc.to_string(), Coverage::Configured));
    }
    let name = doc
        .get("default_permissions")
        .and_then(Item::as_str)
        .unwrap_or("")
        .to_owned();
    if doc.contains_key("sandbox_mode")
        || doc.contains_key("sandbox_workspace_write")
        || name.is_empty()
        || name.starts_with(':')
    {
        return Ok((unchanged, Coverage::Unavailable));
    }
    let Some(profile) = doc
        .get_mut("permissions")
        .and_then(|p| p.get_mut(&name))
        .and_then(Item::as_table_mut)
    else {
        return Ok((unchanged, Coverage::Unavailable));
    };
    let created = !profile.contains_key("filesystem");
    if created {
        profile["filesystem"] = Item::Table(Table::new());
    }
    let Some(files) = profile["filesystem"].as_table_mut() else {
        return Ok((unchanged, Coverage::Unavailable));
    };
    if let Some(rule) = files.get(dir) {
        let state = if rule.as_str() == Some("deny") {
            Coverage::Configured
        } else {
            Coverage::Unavailable
        };
        return Ok((unchanged, state));
    }
    files[dir] = value("deny");
    owned.codex_rules.entry(name).or_insert(created);
    Ok((doc.to_string(), Coverage::Configured))
}

fn replace_selector(doc: &mut DocumentMut, from: &str, to: &str, selector: &str) {
    let (old_key, old_value) = doc.as_table_mut().remove_entry(from).unwrap();
    let mut key = toml_edit::Key::new(to);
    *key.leaf_decor_mut() = old_key.leaf_decor().clone();
    let mut next = toml_edit::Value::from(selector);
    *next.decor_mut() = old_value.as_value().unwrap().decor().clone();
    doc.as_table_mut().insert_formatted(&key, Item::Value(next));
}

fn restore_previous(doc: &mut DocumentMut, dir: &str, owned: &Owned) -> Result<()> {
    ensure!(
        doc.get("permissions").is_none_or(Item::is_table),
        "旧版权限表格式已改变，已保留原设置"
    );
    let active = doc.get("default_permissions").and_then(Item::as_str) == Some(PROFILE);
    if let Some(profile) = doc.get("permissions").and_then(|p| p.get(PROFILE)) {
        let files = profile.get("filesystem").and_then(Item::as_table);
        ensure!(
            profile.as_table().is_some_and(|t| t.len() == 2)
                && files.is_some_and(
                    |t| t.len() == 1 && t.get(dir).and_then(Item::as_str) == Some("deny")
                )
                && profile.get("extends").and_then(Item::as_str) == Some(parent(owned)?),
            "OCE 权限配置已被修改，已保留原设置"
        );
        doc["permissions"].as_table_mut().unwrap().remove(PROFILE);
    }
    if active {
        if owned.workspace_profile() && !doc.contains_key("sandbox_mode") {
            replace_selector(
                doc,
                "default_permissions",
                "sandbox_mode",
                "workspace-write",
            );
            return Ok(());
        }
        doc.remove("default_permissions");
        if let Some(prev) = &owned.previous {
            if owned.legacy {
                if !doc.contains_key("sandbox_mode") {
                    doc["sandbox_mode"] = value(prev);
                }
            } else {
                doc["default_permissions"] = value(prev);
            }
        }
    }
    Ok(())
}
fn parent(owned: &Owned) -> Result<&str> {
    Ok(match (owned.legacy, owned.previous.as_deref()) {
        (true, Some("workspace-write")) | (false, None) => ":workspace",
        (true, Some("read-only")) => ":read-only",
        (false, Some(other)) => other,
        _ => bail!("请先在 Codex 中选择受限沙箱"),
    })
}

// Record each field separately so a user's pre-existing rules survive uninstall.
fn settings(agent: Agent, raw: &str, dir: &str, owned: &mut Owned, remove: bool) -> Result<String> {
    let mut doc: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        use jsonc_parser::{ast::Value as Node, parse_to_ast};
        fn unique(v: &Node) -> bool {
            match v {
                Node::Object(o) => {
                    let mut names = std::collections::HashSet::new();
                    o.properties
                        .iter()
                        .all(|p| names.insert(p.name.as_str()) && unique(&p.value))
                }
                Node::Array(a) => a.elements.iter().all(unique),
                _ => true,
            }
        }
        let doc = serde_json::from_str(raw)
            .map_err(|_| anyhow::anyhow!("仅支持标准 JSON 设置，请检查注释和逗号"))?;
        let parsed = parse_to_ast(raw, &Default::default(), &Default::default())
            .map_err(|_| anyhow::anyhow!("无法解析权限设置"))?;
        ensure!(parsed.value.as_ref().is_some_and(unique), "设置中有重复键");
        doc
    };
    let mut changed = false;
    // Retire only exact values inserted by earlier OCE releases. Never claim
    // ownership of the user's own sandbox or approval choices.
    let old_flags: &[(&str, bool)] = if agent == Agent::ClaudeCode {
        &[
            ("sandbox.enabled", true),
            ("sandbox.allowUnsandboxedCommands", false),
            ("sandbox.autoAllowBashIfSandboxed", false),
        ]
    } else {
        &[("enableTerminalSandbox", true)]
    };
    for &(key, flag) in old_flags {
        let id = format!(".{key}");
        if owned.added.contains(&id) {
            changed |= merge(&mut doc, key, &json!(flag), "", owned, true)?;
            owned.added.retain(|v| v != &id);
        }
    }
    let rules = if agent == Agent::ClaudeCode {
        vec![
            ("permissions.deny", json!(format!("Read(/{dir}/**)"))),
            ("sandbox.filesystem.denyRead", json!(dir)),
        ]
    } else {
        vec![("permissions.deny", json!(format!("read_file({dir})")))]
    };
    if agent == Agent::ClaudeCode {
        let edit = json!(format!("Edit(/{dir}/**)"));
        let token = format!(".permissions.deny={edit}");
        if owned.added.contains(&token) {
            changed |= merge(&mut doc, "permissions.deny", &edit, "", owned, true)?;
            owned.added.retain(|v| v != &token);
        }
    }
    for (key, want) in rules {
        changed |= merge(&mut doc, key, &want, "", owned, remove)?;
    }
    if changed {
        Ok(serde_json::to_string_pretty(&doc)? + "\n")
    } else {
        Ok(raw.into())
    }
}

fn merge(
    doc: &mut Value,
    path: &str,
    want: &Value,
    prefix: &str,
    owned: &mut Owned,
    remove: bool,
) -> Result<bool> {
    let map = doc
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("设置项格式冲突"))?;
    let (key, rest) = path.split_once('.').unwrap_or((path, ""));
    let id = format!("{prefix}.{key}");
    let mut changed = false;
    if !map.contains_key(key) {
        if remove {
            return Ok(false);
        }
        map.insert(
            key.into(),
            if !rest.is_empty() {
                json!({})
            } else if want.is_string() {
                json!([])
            } else {
                want.clone()
            },
        );
        if !owned.added.contains(&id) {
            owned.added.push(id.clone());
        }
        changed = true;
    }
    let item = map.get_mut(key).unwrap();
    if !rest.is_empty() {
        changed |= merge(item, rest, want, &id, owned, remove)?;
    } else if want.is_string() {
        let arr = item
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("拒绝规则不是列表"))?;
        let token = format!("{id}={want}");
        if remove {
            if owned.added.contains(&token)
                && let Some(i) = arr.iter().position(|v| v == want)
            {
                arr.remove(i);
                changed = true;
            }
        } else if !arr.contains(want) {
            arr.push(want.clone());
            if !owned.added.contains(&token) {
                owned.added.push(token);
            }
            changed = true;
        }
    } else if !remove {
        ensure!(item == want, "已有 {id} 与保护设置冲突，请先在客户端调整");
    }
    if remove
        && owned.added.contains(&id)
        && (item.as_object().is_some_and(|v| v.is_empty())
            || item.as_array().is_some_and(|v| v.is_empty())
            || (want.is_boolean() && item == want))
    {
        map.remove(key);
        changed = true;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DIR: &str = "/Users/test/Library/Application Support/OCE";

    #[test]
    fn codex_workspace_roundtrip() -> Result<()> {
        let raw = "# keep\nsandbox_mode = \"workspace-write\" # workspace\napproval_policy = \"on-request\"\n[projects.'/中文 项目']\ntrust_level='trusted'\n";
        let mut owned = Owned::default();
        let (output, coverage) = codex(raw, DIR, &mut owned, false)?;
        assert_eq!(coverage, Coverage::Configured);
        let doc = parse(&output)?;
        assert!(!doc.contains_key("sandbox_mode"));
        assert_eq!(doc["default_permissions"].as_str(), Some(PROFILE));
        let profile = &doc["permissions"][PROFILE];
        assert_eq!(profile["extends"].as_str(), Some(":workspace"));
        assert_eq!(profile["filesystem"][DIR].as_str(), Some("deny"));
        assert!(!owned.migration());
        assert_eq!(codex(&output, DIR, &mut owned, false)?.0, output);
        let mut loaded: Owned = serde_json::from_slice(&serde_json::to_vec(&owned)?)?;
        let modified = output.replace(":workspace", ":read-only");
        assert!(codex(&modified, DIR, &mut loaded, true).is_err());
        let switched = output.replace(
            "default_permissions = \"oce-protected\"",
            "default_permissions = \":read-only\"",
        );
        let removed = codex(&switched, DIR, &mut loaded, true)?.0;
        assert_eq!(
            parse(&removed)?["default_permissions"].as_str(),
            Some(":read-only")
        );
        assert!(!removed.contains(PROFILE) && !removed.contains("sandbox_mode"));
        let edited = output.replace("on-request", "never");
        let restored = codex(&edited, DIR, &mut owned, true)?.0;
        assert_eq!(
            parse(&restored)?["sandbox_mode"].as_str(),
            Some("workspace-write")
        );
        assert!(!restored.contains(PROFILE));
        assert!(restored.contains("# keep") && restored.contains("# workspace"));
        assert!(restored.contains("never") && restored.contains("中文 项目"));
        Ok(())
    }

    #[test]
    fn codex_preserves_unrelated_modes_and_conflicts() -> Result<()> {
        for raw in [
            "sandbox_mode='workspace-write'\n[permissions.oce-protected]\nextends=':read-only'",
            "sandbox_mode='workspace-write'\n[sandbox_workspace_write]\nnetwork_access=true",
            "sandbox_mode='workspace-write'\ndefault_permissions='team'",
            "",
            "sandbox_mode='read-only'",
            "sandbox_mode='danger-full-access'",
            "[sandbox_workspace_write]\nnetwork_access=true",
            "default_permissions=':workspace'",
        ] {
            let mut owned = Owned::default();
            let (out, coverage) = codex(raw, DIR, &mut owned, false)?;
            assert_eq!(out, raw);
            assert_eq!(coverage, Coverage::Unavailable);
            assert!(owned.added.is_empty());
        }
        let raw = "default_permissions='team'\n[permissions.team]\nextends=':workspace'\n[permissions.team.filesystem]\n'/other'='read'\n";
        let mut owned = Owned::default();
        let (output, state) = codex(raw, DIR, &mut owned, false)?;
        assert_eq!(state, Coverage::Configured);
        assert!(output.starts_with(raw));
        assert_eq!(
            parse(&output)?["permissions"]["team"]["filesystem"][DIR].as_str(),
            Some("deny")
        );
        assert_eq!(codex(&output, DIR, &mut owned, false)?.0, output);
        assert_eq!(codex(&output, DIR, &mut owned, true)?.0, raw);
        let overridden = output.replace("\"deny\"", "\"read\"");
        assert_eq!(codex(&overridden, DIR, &mut owned, true)?.0, overridden);
        Ok(())
    }

    #[test]
    fn old_codex_profile_restores_original_policy() -> Result<()> {
        for (previous, legacy, base) in [
            (None, false, ":workspace"),
            (Some("read-only"), true, ":read-only"),
            (Some("team"), false, "team"),
        ] {
            let raw = format!(
                "default_permissions='oce-protected'\n[permissions.team]\nextends=':workspace'\n[permissions.oce-protected]\nextends='{base}'\n[permissions.oce-protected.filesystem]\n'{DIR}'='deny'\n"
            );
            let mut owned = Owned {
                added: vec![PROFILE.into()],
                previous: previous.map(str::to_owned),
                legacy,
                ..Default::default()
            };
            let (out, _) = codex(&raw, DIR, &mut owned, false)?;
            let doc = parse(&out)?;
            assert!(!out.contains(PROFILE));
            let key = if legacy {
                "sandbox_mode"
            } else {
                "default_permissions"
            };
            assert_eq!(doc.get(key).and_then(Item::as_str), previous);
            assert_eq!(out.contains("deny"), previous == Some("team"));
            assert_eq!(codex(&out, DIR, &mut owned, false)?.0, out);
        }
        Ok(())
    }

    #[test]
    fn keep_terminal_network_and_approval_choices() -> Result<()> {
        for agent in [Agent::ClaudeCode, Agent::AgyCli] {
            for enabled in [true, false] {
                let mut owned = Owned::default();
                let raw = json!({"enableTerminalSandbox":enabled,"sandbox":{"enabled":enabled,"allowUnsandboxedCommands":true,"autoAllowBashIfSandboxed":true,"network":{"allowedDomains":["example.org"]}}});
                let output = settings(agent, &raw.to_string(), DIR, &mut owned, false)?;
                let mut value: Value = serde_json::from_str(&output)?;
                assert_eq!(value["enableTerminalSandbox"], enabled);
                assert!(value["permissions"]["deny"].is_array());
                if agent == Agent::ClaudeCode {
                    value["sandbox"]
                        .as_object_mut()
                        .unwrap()
                        .remove("filesystem");
                }
                assert_eq!(value["sandbox"], raw["sandbox"]);
                assert_eq!(
                    serde_json::from_str::<Value>(&settings(
                        agent, &output, DIR, &mut owned, true
                    )?)?,
                    raw
                );
            }
        }
        Ok(())
    }
    #[test]
    fn retire_only_owned_flags_once() -> Result<()> {
        let mut owned = Owned {
            added: vec![
                ".sandbox.enabled".into(),
                ".sandbox.allowUnsandboxedCommands".into(),
                ".sandbox.autoAllowBashIfSandboxed".into(),
            ],
            ..Default::default()
        };
        let raw = r#"{"sandbox":{"enabled":true,"allowUnsandboxedCommands":false,"autoAllowBashIfSandboxed":true}}"#;
        let out = settings(Agent::ClaudeCode, raw, DIR, &mut owned, false)?;
        let mut value: Value = serde_json::from_str(&out)?;
        assert!(value["sandbox"].get("enabled").is_none());
        assert!(value["sandbox"].get("allowUnsandboxedCommands").is_none());
        assert_eq!(value["sandbox"]["autoAllowBashIfSandboxed"], true);
        value["sandbox"]["enabled"] = json!(true);
        let again = settings(Agent::ClaudeCode, &value.to_string(), DIR, &mut owned, true)?;
        assert_eq!(
            serde_json::from_str::<Value>(&again)?["sandbox"]["enabled"],
            true
        );
        let mut agy = Owned {
            added: vec![".enableTerminalSandbox".into()],
            ..Default::default()
        };
        let out = settings(
            Agent::AgyCli,
            r#"{"enableTerminalSandbox":true}"#,
            DIR,
            &mut agy,
            false,
        )?;
        assert!(
            serde_json::from_str::<Value>(&out)?
                .get("enableTerminalSandbox")
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn remove_only_owned_rules_and_preserve_new_settings() -> Result<()> {
        for agent in [Agent::ClaudeCode, Agent::AgyCli] {
            let mut owned = Owned::default();
            let original =
                json!({"sandbox":{"enabled":true},"permissions":{"deny":["existing"]},"other":123});
            let out = settings(agent, &original.to_string(), DIR, &mut owned, false)?;
            assert_eq!(settings(agent, &out, DIR, &mut owned, false)?, out);
            let mut changed: Value = serde_json::from_str(&out)?;
            changed["permissions"]["deny"]
                .as_array_mut()
                .unwrap()
                .push(json!("later"));
            let restored = settings(agent, &changed.to_string(), DIR, &mut owned, true)?;
            let mut expected = original;
            expected["permissions"]["deny"] = json!(["existing", "later"]);
            assert_eq!(serde_json::from_str::<Value>(&restored)?, expected);
            let mut user = Owned::default();
            assert_eq!(settings(agent, &out, DIR, &mut user, false)?, out);
            assert!(user.added.is_empty());
            assert_eq!(settings(agent, &out, DIR, &mut user, true)?, out);
        }
        Ok(())
    }

    #[test]
    fn settings_lifecycle_on_disk() -> Result<()> {
        let root = std::env::temp_dir().join(format!("oce-guard-{}", std::process::id()));
        fs::create_dir(&root)?;
        for agent in agents::ALL {
            let guard = Guard {
                agent,
                dir: root.join("App Data"),
                record: root.join("App Data/owner.json"),
                file: root.join("settings"),
            };
            if agent == Agent::Codex {
                fs::write(
                    &guard.file,
                    "default_permissions='team'\n[permissions.team]\nextends=':workspace'\n",
                )?;
            }
            assert!(guard.status()?.pending);
            guard.apply(false)?;
            assert!(!guard.status()?.pending);
            let expected = read(&guard.file)?;
            guard.apply(false)?;
            assert_eq!(expected, read(&guard.file)?);
            guard.apply(true)?;
            if agent == Agent::Codex {
                assert!(!read(&guard.file)?.contains("deny"));
                fs::remove_file(&guard.file)?;
            }
            assert!(!guard.file.exists() && !guard.record.exists());
            guard.apply(true)?;
        }
        fs::remove_dir(root.join("App Data"))?;
        fs::remove_dir(root)?;
        Ok(())
    }
    #[test]
    fn conflicts_do_not_overwrite_agent_preferences() {
        for raw in [
            r#"{"permissions":{},"permissions":{}}"#,
            r#"{"permissions":{"deny":"invalid"}}"#,
        ] {
            assert!(settings(Agent::ClaudeCode, raw, DIR, &mut Owned::default(), false).is_err());
        }
        assert!(
            settings(
                Agent::AgyCli,
                r#"{"permissions":null}"#,
                DIR,
                &mut Owned::default(),
                false
            )
            .is_err()
        );
    }
}
