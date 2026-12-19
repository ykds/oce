use super::*;
#[cfg(target_os = "macos")]
use std::os::unix::fs::PermissionsExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Codex,
    ClaudeCode,
    AgyCli,
    ClaudeDesktop,
    OpenCode,
    Cursor,
    Gemini,
    VSCode,
}
use Agent::*;
pub const ALL: [Agent; 3] = [Codex, ClaudeCode, AgyCli];
// Only the confirmed OCE uninstaller visits registrations from older releases.
pub(super) const LEGACY: [Agent; 5] = [ClaudeDesktop, OpenCode, Cursor, Gemini, VSCode];

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Codex => "Codex",
            ClaudeCode => "Claude Code",
            ClaudeDesktop => "Claude Desktop",
            AgyCli => "AGY CLI",
            OpenCode => "OpenCode",
            Cursor => "Cursor",
            Gemini => "Gemini CLI",
            VSCode => "VS Code",
        }
    }
    pub fn group(self) -> &'static str {
        match self {
            Codex => "mcp_servers",
            OpenCode => "mcp",
            VSCode => "servers",
            _ => "mcpServers",
        }
    }
    fn executables(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Codex => (&["Codex"], &["codex"]),
            ClaudeCode => (&[], &["claude"]),
            AgyCli => (&[], &["agy"]),
            _ => (&[], &[]),
        }
    }
    pub(super) fn custom(home: &Path, key: &str, fallback: &str) -> PathBuf {
        if !cfg!(any(test, feature = "mirror"))
            && let Some(dir) = std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        {
            return dir;
        }
        home.join(fallback)
    }
    pub(super) fn config(self, home: &Path) -> PathBuf {
        let custom = |key: &str, fallback: &str| Self::custom(home, key, fallback);
        match self {
            Codex => custom("CODEX_HOME", ".codex").join("config.toml"),
            ClaudeCode => {
                let dir = custom("CLAUDE_CONFIG_DIR", ".claude");
                let legacy = dir.join(".claude.json");
                if legacy.is_file() {
                    return legacy;
                }
                if dir == home.join(".claude") {
                    home.join(".claude.json")
                } else {
                    dir.with_file_name(format!(
                        "{}.json",
                        dir.file_name().unwrap_or_default().to_string_lossy()
                    ))
                }
            }
            ClaudeDesktop => support(home).join("Claude/claude_desktop_config.json"),
            AgyCli => home.join(".gemini/config/mcp_config.json"),
            OpenCode => {
                let base = custom("XDG_CONFIG_HOME", ".config").join("opencode");
                let jsonc = base.join("opencode.jsonc");
                if jsonc.is_file() {
                    jsonc
                } else {
                    base.join("opencode.json")
                }
            }
            Cursor => home.join(".cursor/mcp.json"),
            Gemini => home.join(".gemini/settings.json"),
            VSCode => support(home).join("Code/User/mcp.json"),
        }
    }
}

fn support(home: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    return Agent::custom(home, "APPDATA", "AppData/Roaming");
    #[cfg(target_os = "macos")]
    return home.join("Library/Application Support");
}

pub struct Target {
    pub agent: Agent,
    pub detected: bool,
    pub file: PathBuf,
    pub registration: Result<Registration>,
}

pub(super) fn home() -> Result<PathBuf> {
    #[cfg(any(test, feature = "mirror"))]
    {
        let root = if std::env::var_os("MCP_CHECK").is_some() {
            "mcp-check"
        } else {
            "agents"
        };
        Ok(PathBuf::from(".tools/sandbox").join(root))
    }
    #[cfg(not(any(test, feature = "mirror")))]
    std::env::home_dir().ok_or_else(|| anyhow::anyhow!("无法定位用户目录"))
}

// Only an enabled entry for this executable counts, not merely an installed client.
pub fn registered() -> bool {
    let (Ok(home), Ok(exe)) = (home(), std::env::current_exe()) else {
        return false;
    };
    scan_at(home, exe).iter().any(|target| {
        target.can_share()
            && target
                .registration
                .as_ref()
                .is_ok_and(|r| r.state == Status::Installed)
    })
}

impl Target {
    pub fn can_share(&self) -> bool {
        // Desktop-only installations use the same config as the CLI.
        self.agent != AgyCli || self.detected
    }
}

pub fn scan() -> Result<Vec<Target>> {
    let exe = std::env::current_exe()?;
    let home = home()?;
    Ok(scan_at(home, exe))
}

fn scan_at(home: PathBuf, exe: PathBuf) -> Vec<Target> {
    let apps = if cfg!(any(test, feature = "mirror")) {
        vec![home.join("Applications")]
    } else {
        vec![home.join("Applications"), PathBuf::from("/Applications")]
    };
    let mut bins: Vec<_> = [
        ".local/bin",
        ".bun/bin",
        ".volta/bin",
        ".npm-global/bin",
        "bin",
    ]
    .iter()
    .map(|dir| home.join(dir))
    .collect();
    if !cfg!(any(test, feature = "mirror")) {
        #[cfg(target_os = "windows")]
        {
            bins.push(support(&home).join("npm"));
            bins.push(
                Agent::custom(&home, "LOCALAPPDATA", "AppData/Local").join("Microsoft/WindowsApps"),
            );
        }
        #[cfg(target_os = "macos")]
        bins.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        bins.extend(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter(|p| p.is_absolute()),
        );
    }
    // Finder launches do not inherit shell version-manager paths.
    for root in [
        ".nvm/versions/node",
        ".asdf/installs/nodejs",
        ".local/share/mise/installs/node",
    ] {
        if let Ok(versions) = fs::read_dir(home.join(root)) {
            bins.extend(versions.flatten().map(|v| v.path().join("bin")));
        }
    }
    ALL.into_iter()
        .map(|agent| {
            let (names, commands) = agent.executables();
            let detected = cfg!(target_os = "macos")
                && apps.iter().any(|d| {
                    names
                        .iter()
                        .any(|name| d.join(format!("{name}.app/Contents/Info.plist")).is_file())
                })
                || bins.iter().any(|d| {
                    commands.iter().any(|cmd| {
                        #[cfg(target_os = "windows")]
                        return ["exe", "cmd", "bat", "ps1"]
                            .iter()
                            .any(|ext| d.join(cmd).with_extension(ext).is_file());
                        #[cfg(target_os = "macos")]
                        fs::metadata(d.join(cmd))
                            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                    })
                });
            let file = agent.config(&home);
            let registration = Registration::at(agent, file.clone(), exe.clone());
            Target {
                agent,
                detected,
                file,
                registration,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_apps_do_not_count_as_agy_cli() -> Result<()> {
        let home = std::env::temp_dir().join(format!("oce-agents-{}", std::process::id()));
        let scan = || {
            scan_at(
                home.clone(),
                PathBuf::from("/Applications/OCE.app/Contents/MacOS/oce"),
            )
        };
        for path in [
            "Applications/Antigravity.app/Contents/Info.plist",
            ".local/bin/antigravity",
            ".local/bin/opencode",
            ".local/bin/cursor",
        ] {
            let file = home.join(path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(&file, "")?;
            #[cfg(target_os = "macos")]
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
        }
        let rows = scan();
        assert_eq!(
            rows.iter().map(|t| t.agent.name()).collect::<Vec<_>>(),
            ["Codex", "Claude Code", "AGY CLI"]
        );
        assert!(!rows[2].detected);
        assert!(!rows[2].can_share());
        fs::rename(
            home.join(".local/bin/antigravity"),
            home.join(if cfg!(target_os = "windows") {
                ".local/bin/agy.cmd"
            } else {
                ".local/bin/agy"
            }),
        )?;
        assert!(scan()[2].detected);
        assert!(scan()[2].can_share());
        assert_eq!(rows[2].file, home.join(".gemini/config/mcp_config.json"));
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
