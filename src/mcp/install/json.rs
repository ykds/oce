//! Edit only the target property. Client files can contain JSONC comments, private
//! account data and numbers that must not be serialized through a generic Value.
use super::*;
use jsonc_parser::{
    CollectOptions, ParseOptions,
    ast::{Object, Value},
    parse_to_ast,
    tokens::Token,
};
use serde_json::json;

fn object<'a>(parent: &'a Object<'a>, key: &str) -> Result<Option<&'a Object<'a>>> {
    let n = parent
        .properties
        .iter()
        .filter(|p| p.name.as_str() == key)
        .count();
    ensure!(n <= 1, "配置含重复键，请先处理");
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(
        parent
            .get_object(key)
            .ok_or_else(|| anyhow::anyhow!("配置项格式不兼容"))?,
    ))
}

fn state(agent: Agent, server: &Object, exe: &Path) -> Status {
    let mut keys = std::collections::HashSet::new();
    if server
        .properties
        .iter()
        .any(|p| !keys.insert(p.name.as_str()))
        || ["url", "serverUrl", "httpUrl"]
            .iter()
            .any(|key| server.get(key).is_some())
    {
        return Status::Conflict;
    }
    let cmd = if agent == Agent::OpenCode {
        if !server
            .get_string("type")
            .is_some_and(|s| s.value == "local")
        {
            return Status::Conflict;
        }
        match server.get_array("command").map(|a| a.elements.as_slice()) {
            Some([Value::StringLit(cmd), Value::StringLit(flag)]) if flag.value == "--mcp" => cmd,
            _ => return Status::Conflict,
        }
    } else {
        if !matches!(server.get_array("args").map(|a|a.elements.as_slice()),Some([Value::StringLit(v)]) if v.value=="--mcp")
            || server
                .get_string("type")
                .is_some_and(|s| s.value != "stdio")
        {
            return Status::Conflict;
        }
        let Some(cmd) = server.get_string("command") else {
            return Status::Conflict;
        };
        cmd
    };
    let disabled = server.get_boolean("disabled").is_some_and(|b| b.value)
        || server.get_boolean("enabled").is_some_and(|b| !b.value);
    command_status(&cmd.value, exe, disabled)
}

pub(super) fn process(
    agent: Agent,
    raw: &str,
    exe: &Path,
    remove: Option<bool>,
) -> Result<(Status, String)> {
    let input = if raw.trim().is_empty() { "{}" } else { raw };
    let parsed = parse_to_ast(
        input,
        &CollectOptions {
            tokens: remove == Some(true),
            ..Default::default()
        },
        &ParseOptions {
            allow_missing_commas: false,
            allow_loose_object_property_names: false,
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            ..Default::default()
        },
    )
    .map_err(|_| anyhow::anyhow!("无法解析 JSON 配置"))?;
    let Some(Value::Object(root)) = parsed.value else {
        bail!("配置根节点必须为对象")
    };
    let group = object(&root, agent.group())?;
    let entry = group.map(|g| object(g, "oce")).transpose()?.flatten();
    let current = entry.map_or(Status::Available, |server| state(agent, server, exe));
    let Some(remove) = remove else {
        return Ok((current, String::new()));
    };
    let mut out = input.to_owned();
    if remove {
        let g = group.unwrap();
        let prop = g.get("oce").unwrap();
        let r = prop.range;
        let tokens = parsed.tokens.unwrap();
        let before = tokens.iter().rev().find(|t| t.range.end <= r.start);
        let after = tokens.iter().find(|t| t.range.start >= r.end);
        let comma = |t: &&jsonc_parser::tokens::TokenAndRange| matches!(t.token, Token::Comma);
        if let Some(next) = after.filter(comma) {
            out.replace_range(next.range.start..next.range.end, "");
        } else if let Some(prev) = before.filter(comma) {
            out.replace_range(r.start..r.end, "");
            out.replace_range(prev.range.start..prev.range.end, "");
            return Ok((current, out));
        }
        out.replace_range(r.start..r.end, "");
    } else if let Some(server) = entry {
        let cmd = if agent == Agent::OpenCode {
            match &server.get_array("command").unwrap().elements[0] {
                Value::StringLit(s) => s,
                _ => unreachable!(),
            }
        } else {
            server.get_string("command").unwrap()
        };
        let mut edits = vec![(cmd.range, serde_json::to_string(exe)?)];
        for (k, v) in [("enabled", true), ("disabled", false)] {
            if let Some(b) = server.get_boolean(k)
                && b.value != v
            {
                edits.push((b.range, v.to_string()))
            }
        }
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, value) in edits {
            out.replace_range(r.start..r.end, &value)
        }
    } else {
        let server = match agent {
            Agent::OpenCode => json!({"type":"local","command":[exe,"--mcp"],"enabled":true}),
            Agent::VSCode | Agent::ClaudeCode => {
                json!({"type":"stdio","command":exe,"args":["--mcp"]})
            }
            _ => json!({"command":exe,"args":["--mcp"]}),
        };
        let (parent, key, val) = if let Some(g) = group {
            (g, "oce", server)
        } else {
            (&root, agent.group(), json!({"oce":server}))
        };
        let comma = if parent.properties.is_empty() {
            ""
        } else {
            ","
        };
        out.insert_str(parent.range.start + 1, &format!("\"{key}\": {val}{comma}"));
    }
    Ok((current, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "windows")]
    const APP: &str = "C:/中文 工具/OCE/oce.exe";
    #[cfg(target_os = "macos")]
    const APP: &str = "/Applications/OCE.app/Contents/MacOS/oce";
    #[test]
    fn all_json_clients_preserve_unrelated_data_and_relocate() -> Result<()> {
        for agent in agents::ALL
            .into_iter()
            .chain(agents::LEGACY)
            .filter(|a| *a != Agent::Codex)
        {
            #[cfg(target_os = "windows")]
            let old = Path::new("C:/旧 目录/oce.exe");
            #[cfg(target_os = "macos")]
            let old = Path::new("/tmp/Old.app/Contents/MacOS/oce");
            let exe = Path::new(APP);
            let raw = r#"{"中文": 123456789012345678901234567890, "unrelated":true}"#;
            let (_, out) = process(agent, raw, old, Some(false))?;
            assert!(out.contains(&raw[1..]));
            let v: serde_json::Value = serde_json::from_str(&out)?;
            let entry = &v[agent.group()]["oce"];
            if agent == Agent::OpenCode {
                assert_eq!(entry["command"], json!([old, "--mcp"]));
                assert_eq!(entry["type"], "local");
            } else {
                assert_eq!(entry["args"], json!(["--mcp"]));
                assert_eq!(entry["command"], json!(old));
            }
            assert!(matches!(inspect(agent, &out, exe)?, Status::Moved(_)));
            let (_, out) = process(agent, &out, exe, Some(false))?;
            assert_eq!(inspect(agent, &out, exe)?, Status::Installed);
            let (_, out) = process(agent, &out, exe, Some(true))?;
            assert!(out.contains(&raw[1..]));
            assert_eq!(inspect(agent, &out, exe)?, Status::Available);
        }
        Ok(())
    }
    #[test]
    fn jsonc_survives_comments_and_commas() -> Result<()> {
        let exe = Path::new(APP);
        let agent = Agent::VSCode;
        let other = r#""other": {"command":"x"}"#;
        let ours = format!(r#""oce":{{"command":"{APP}","args":["--mcp"]}}"#);
        for entries in [
            format!("{other},/* a */{ours}"),
            format!("{ours},/* a */{other},"),
            format!("{other},{ours}/* a */,"),
        ] {
            let raw = format!(r#"{{"servers":{{{entries}}}}}"#);
            let (_, out) = process(agent, &raw, exe, Some(true))?;
            assert!(out.contains(other) && out.contains("/* a */"));
            assert_eq!(inspect(agent, &out, exe)?, Status::Available);
        }
        Ok(())
    }
    #[test]
    fn ambiguous_or_unknown_entries_are_not_owned() -> Result<()> {
        let agent = Agent::ClaudeCode;
        let exe = Path::new(APP);
        for raw in [
            r#"{"mcpServers":{},"mcpServers":{}}"#,
            r#"{"mcpServers":{"oce":{},"oce":{}}}"#,
            r#"{"mcpServers":{"oce":{"url":"http://localhost"}}}"#,
            r#"{"mcpServers":{"oce":{"command":"other","args":["--mcp"]}}}"#,
        ] {
            assert!(matches!(
                inspect(agent, raw, exe),
                Err(_) | Ok(Status::Conflict)
            ));
        }
        Ok(())
    }
}
