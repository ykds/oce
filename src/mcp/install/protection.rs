//! Remove matching rules recorded by older releases. Never add client permissions.
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

const PROFILE: &str = "oce-protected";
#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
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

impl Owned {
    fn workspace_profile(&self) -> bool {
        self.legacy && self.previous.as_deref() == Some("workspace-write")
    }
}
pub struct LegacyGuard {
    agent: Agent,
    file: PathBuf,
    dir: PathBuf,
    record: PathBuf,
}
impl LegacyGuard {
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

    fn edit(&self, raw: &str, owned: &Owned) -> Result<String> {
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
            codex(raw, dir, owned)
        } else {
            settings(self.agent, raw, dir, owned)
        }
    }

    fn ownership(&self) -> Result<Owned> {
        let data = read(&self.record)?;
        let owned: Owned =
            serde_json::from_str(&data).map_err(|_| anyhow::anyhow!("保护记录异常"))?;
        ensure!(
            owned.file == self.file,
            "客户端配置路径已变更，请检查原配置"
        );
        Ok(owned)
    }

    // An existing user-authored rule is not permission to remove it.
    pub fn can_restore(&self) -> Result<bool> {
        if !self.record.try_exists()? {
            return Ok(false);
        }
        let owned = self.ownership()?;
        let raw = read(&self.file)?;
        Ok(self.edit(&raw, &owned)? != raw)
    }

    pub fn restore(&self) -> Result<()> {
        if !self.record.try_exists()? {
            return Ok(());
        }
        ensure!(!self.dir.is_symlink(), "OCE 数据目录异常");
        let owned = self.ownership()?;
        let raw = read(&self.file)?;
        let output = self.edit(&raw, &owned)?;
        if output != raw {
            ensure!(
                !self.file.parent().unwrap().is_symlink(),
                "配置目录为符号链接，请手动管理"
            );
            ensure!(read(&self.file)? == raw, "配置已变更，请重新检测");
            if owned.created && (output.trim().is_empty() || output.trim() == "{}") {
                fs::remove_file(&self.file)?;
            } else {
                crate::config::atomic_write(&self.file, output.as_bytes())?;
            }
        }
        fs::remove_file(&self.record)?;
        Ok(())
    }
}

fn codex(raw: &str, dir: &str, owned: &Owned) -> Result<String> {
    let mut doc = parse(raw)?;
    let mut changed = owned.added.iter().any(|v| v == PROFILE);
    if changed {
        restore_previous(&mut doc, dir, owned)?;
    }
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
    Ok(if changed {
        doc.to_string()
    } else {
        raw.to_owned()
    })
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
    if let Some(profiles) = doc.get("permissions").and_then(Item::as_table) {
        ensure!(
            !profiles.iter().any(|(name, item)| name != PROFILE
                && item.get("extends").and_then(Item::as_str) == Some(PROFILE)),
            "其他权限模板仍依赖 oce-protected，已保留原配置"
        );
    }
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

fn settings(agent: Agent, raw: &str, dir: &str, owned: &Owned) -> Result<String> {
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
        if owned.added.contains(&format!(".{key}")) {
            changed |= remove_owned(&mut doc, key, &json!(flag), "", owned)?;
        }
    }
    let rules = if agent == Agent::ClaudeCode {
        vec![
            ("permissions.deny", json!(format!("Read(/{dir}/**)"))),
            ("permissions.deny", json!(format!("Edit(/{dir}/**)"))),
            ("sandbox.filesystem.denyRead", json!(dir)),
        ]
    } else {
        vec![("permissions.deny", json!(format!("read_file({dir})")))]
    };
    for (key, want) in rules {
        if owned.added.contains(&format!(".{key}={want}")) {
            changed |= remove_owned(&mut doc, key, &want, "", owned)?;
        }
    }
    if changed {
        Ok(serde_json::to_string_pretty(&doc)? + "\n")
    } else {
        Ok(raw.into())
    }
}

fn remove_owned(
    doc: &mut Value,
    path: &str,
    want: &Value,
    prefix: &str,
    owned: &Owned,
) -> Result<bool> {
    let map = doc
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("设置项格式冲突"))?;
    let (key, rest) = path.split_once('.').unwrap_or((path, ""));
    let id = format!("{prefix}.{key}");
    let mut changed = false;
    let Some(item) = map.get_mut(key) else {
        return Ok(false);
    };
    if !rest.is_empty() {
        changed = remove_owned(item, rest, want, &id, owned)?;
    } else if want.is_string() {
        let arr = item
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("拒绝规则不是列表"))?;
        if let Some(i) = arr.iter().position(|v| v == want) {
            arr.remove(i);
            changed = true;
        }
    }
    if owned.added.contains(&id)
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
        let output = format!(
            "# keep\ndefault_permissions = \"oce-protected\" # workspace\napproval_policy = \"on-request\"\n[projects.'/中文 项目']\ntrust_level='trusted'\n[permissions.oce-protected]\nextends=':workspace'\n[permissions.oce-protected.filesystem]\n'{DIR}'='deny'\n"
        );
        let owned = Owned {
            added: vec![PROFILE.into()],
            previous: Some("workspace-write".into()),
            legacy: true,
            ..Default::default()
        };
        let dependent = format!("{output}\n[permissions.team]\nextends='oce-protected'\n");
        assert!(codex(&dependent, DIR, &owned).is_err());
        let registered = format!("{output}\n[mcp_servers.oce]\ncommand='oce'\n");
        let kept = codex(&registered, DIR, &owned)?;
        assert_eq!(
            parse(&kept)?["mcp_servers"]["oce"]["command"].as_str(),
            Some("oce")
        );
        let modified = output.replace(":workspace", ":read-only");
        assert!(codex(&modified, DIR, &owned).is_err());
        let switched = output.replace(
            "default_permissions = \"oce-protected\"",
            "default_permissions = \":read-only\"",
        );
        let removed = codex(&switched, DIR, &owned)?;
        assert_eq!(
            parse(&removed)?["default_permissions"].as_str(),
            Some(":read-only")
        );
        assert!(!removed.contains(PROFILE) && !removed.contains("sandbox_mode"));
        let edited = output.replace("on-request", "never");
        let restored = codex(&edited, DIR, &owned)?;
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
            assert_eq!(codex(raw, DIR, &Owned::default())?, raw);
        }
        let raw = "default_permissions='team'\n[permissions.team]\nextends=':workspace'\n[permissions.team.filesystem]\n'/other'='read'\n";
        let output = format!("{raw}'{DIR}' = \"deny\"\n");
        let mut owned = Owned::default();
        assert_eq!(codex(&output, DIR, &owned)?, output);
        owned.codex_rules.insert("team".into(), false);
        assert_eq!(codex(&output, DIR, &owned)?, raw);
        let overridden = output.replace("\"deny\"", "\"read\"");
        assert_eq!(codex(&overridden, DIR, &owned)?, overridden);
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
            let owned = Owned {
                added: vec![PROFILE.into()],
                previous: previous.map(str::to_owned),
                legacy,
                ..Default::default()
            };
            let out = codex(&raw, DIR, &owned)?;
            let doc = parse(&out)?;
            assert!(!out.contains(PROFILE));
            let key = if legacy {
                "sandbox_mode"
            } else {
                "default_permissions"
            };
            assert_eq!(doc.get(key).and_then(Item::as_str), previous);
            assert!(!out.contains("deny"));
            assert_eq!(codex(&out, DIR, &owned)?, out);
        }
        Ok(())
    }

    #[test]
    fn keep_terminal_network_and_approval_choices() -> Result<()> {
        for agent in [Agent::ClaudeCode, Agent::AgyCli] {
            for enabled in [true, false] {
                let raw = json!({"enableTerminalSandbox":enabled,"sandbox":{"enabled":enabled,"allowUnsandboxedCommands":true,"autoAllowBashIfSandboxed":true,"network":{"allowedDomains":["example.org"]}}});
                assert_eq!(
                    settings(agent, &raw.to_string(), DIR, &Owned::default())?,
                    raw.to_string()
                );
            }
        }
        Ok(())
    }
    #[test]
    fn retire_only_owned_flags_once() -> Result<()> {
        let owned = Owned {
            added: vec![
                ".sandbox.enabled".into(),
                ".sandbox.allowUnsandboxedCommands".into(),
                ".sandbox.autoAllowBashIfSandboxed".into(),
            ],
            ..Default::default()
        };
        let raw = r#"{"sandbox":{"enabled":true,"allowUnsandboxedCommands":false,"autoAllowBashIfSandboxed":true}}"#;
        let out = settings(Agent::ClaudeCode, raw, DIR, &owned)?;
        let mut value: Value = serde_json::from_str(&out)?;
        assert!(value["sandbox"].get("enabled").is_none());
        assert!(value["sandbox"].get("allowUnsandboxedCommands").is_none());
        assert_eq!(value["sandbox"]["autoAllowBashIfSandboxed"], true);
        value["sandbox"]["enabled"] = json!(true);
        let again = settings(
            Agent::ClaudeCode,
            &value.to_string(),
            DIR,
            &Owned::default(),
        )?;
        assert_eq!(
            serde_json::from_str::<Value>(&again)?["sandbox"]["enabled"],
            true
        );
        let agy = Owned {
            added: vec![".enableTerminalSandbox".into()],
            ..Default::default()
        };
        let out = settings(
            Agent::AgyCli,
            r#"{"enableTerminalSandbox":true}"#,
            DIR,
            &agy,
        )?;
        assert!(
            serde_json::from_str::<Value>(&out)?
                .get("enableTerminalSandbox")
                .is_none()
        );
        Ok(())
    }

    fn fixture(agent: Agent, dir: &str) -> (Value, Owned) {
        let mut owned = Owned::default();
        let mut data = json!({});
        let rule = if agent == Agent::ClaudeCode {
            data["sandbox"] = json!({"filesystem":{"denyRead":[dir]}});
            owned.added.extend(
                [
                    ".sandbox",
                    ".sandbox.filesystem",
                    ".sandbox.filesystem.denyRead",
                ]
                .map(String::from),
            );
            owned
                .added
                .push(format!(".sandbox.filesystem.denyRead={}", json!(dir)));
            format!("Read(/{dir}/**)")
        } else {
            format!("read_file({dir})")
        };
        owned.added.extend([
            ".permissions".to_string(),
            ".permissions.deny".to_string(),
            format!(".permissions.deny={}", json!(rule)),
        ]);
        data["permissions"] = json!({"deny":[rule]});
        (data, owned)
    }

    #[test]
    fn remove_only_owned_rules_and_preserve_new_settings() -> Result<()> {
        for agent in [Agent::ClaudeCode, Agent::AgyCli] {
            let (mut data, owned) = fixture(agent, DIR);
            data["permissions"]["deny"]
                .as_array_mut()
                .unwrap()
                .push(json!("later"));
            data["sandbox"]["enabled"] = json!(true);
            let raw = data.to_string();
            assert_eq!(settings(agent, &raw, DIR, &Owned::default())?, raw);
            let restored = settings(agent, &raw, DIR, &owned)?;
            assert_eq!(
                serde_json::from_str::<Value>(&restored)?,
                json!({"sandbox":{"enabled":true},"permissions":{"deny":["later"]}})
            );
            assert_eq!(settings(agent, &restored, DIR, &owned)?, restored);
        }
        Ok(())
    }

    #[test]
    fn settings_lifecycle_on_disk() -> Result<()> {
        let root = std::env::temp_dir().join(format!("oce-guard-{}", std::process::id()));
        fs::create_dir(&root)?;
        for agent in agents::ALL {
            let guard = LegacyGuard {
                agent,
                dir: root.join("App Data"),
                record: root.join("App Data/owner.json"),
                file: root.join("settings"),
            };
            fs::create_dir_all(&guard.dir)?;
            let dir = guard.dir.to_str().unwrap();
            #[cfg(target_os = "windows")]
            let normalized = dir.replace('\\', "/");
            #[cfg(target_os = "windows")]
            let dir = normalized.as_str();
            let (raw, mut owned) = if agent == Agent::Codex {
                let mut owned = Owned::default();
                owned.codex_rules.insert("team".to_string(), true);
                (
                    format!(
                        "default_permissions='team'\n[permissions.team]\nextends=':workspace'\n[permissions.team.filesystem]\n'{dir}'='deny'\n"
                    ),
                    owned,
                )
            } else {
                let (data, mut owned) = fixture(agent, dir);
                owned.created = true;
                (data.to_string(), owned)
            };
            fs::write(&guard.file, &raw)?;
            assert!(!guard.can_restore()?);
            guard.restore()?;
            assert_eq!(read(&guard.file)?, raw);
            owned.file = guard.file.clone();
            fs::write(&guard.record, serde_json::to_vec(&owned)?)?;
            assert!(guard.can_restore()?);
            guard.restore()?;
            assert!(!guard.can_restore()?);
            if agent == Agent::Codex {
                assert!(!read(&guard.file)?.contains("deny"));
                fs::remove_file(&guard.file)?;
            }
            assert!(!guard.file.exists() && !guard.record.exists());
            guard.restore()?;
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
            assert!(
                settings(
                    Agent::ClaudeCode,
                    raw,
                    DIR,
                    &fixture(Agent::ClaudeCode, DIR).1
                )
                .is_err()
            );
        }
        assert!(
            settings(
                Agent::AgyCli,
                r#"{"permissions":null}"#,
                DIR,
                &fixture(Agent::AgyCli, DIR).1
            )
            .is_err()
        );
    }
}
