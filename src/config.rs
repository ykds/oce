use crate::local_password::{Encrypted, KEY_FILE};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn read_mode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Flag(bool),
        Legacy(String),
    }
    match Stored::deserialize(d)? {
        Stored::Flag(v) => Ok(v),
        Stored::Legacy(v) => match v.as_str() {
            "keychain" => Ok(true),
            "never" | "session" => Ok(false),
            _ => Err(serde::de::Error::custom("未知密码存储方式")),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Engine {
    Postgres,
    ClickHouse,
    MongoDB,
    TDengine,
}
use Engine::*;
fn new_profile_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Consecutive profiles can share a clock tick. Keep the existing hex format
    // while reserving distinct session keys even if the clock moves backwards.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    NEXT.fetch_max(now, Ordering::Relaxed);
    format!("{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

impl Engine {
    pub fn title(self) -> &'static str {
        match self {
            Postgres => "PostgreSQL",
            ClickHouse => "ClickHouse",
            MongoDB => "MongoDB",
            TDengine => "TDengine",
        }
    }
    pub fn new_profile(self) -> Profile {
        let (port, user) = match self {
            Postgres => (5432, "postgres"),
            ClickHouse => (8123, "default"),
            MongoDB => (27017, ""),
            TDengine => (6041, "root"),
        };
        Profile {
            id: new_profile_id(),
            engine: self,
            name: self.title().into(),
            cluster: Default::default(),
            host: "localhost".into(),
            port,
            user: user.into(),
            db: String::new(),
            tls: false,
            ws: false,
            needs_password: false,
            remember: true,
            password: String::new(),
            encrypted: None,
            auth: "admin".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub engine: Engine,
    pub name: String,
    #[serde(default, skip_serializing_if = "crate::nodes::Cluster::empty")]
    pub cluster: crate::nodes::Cluster,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub db: String,
    pub tls: bool,
    pub ws: bool,
    #[serde(default, deserialize_with = "read_mode")]
    pub remember: bool,
    #[serde(default)]
    pub needs_password: bool,
    pub auth: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) encrypted: Option<Encrypted>,
    #[serde(skip)]
    pub password: String,
}
impl Profile {
    pub fn has_saved_password(&self) -> bool {
        self.needs_password && self.encrypted.is_some() && self.password.is_empty()
    }

    fn saved_profile<'a>(&self, list: &'a [Profile]) -> Result<&'a Profile> {
        list.iter()
            .find(|old| {
                old.id == self.id && old.remember && old.needs_password && old.encrypted.is_some()
            })
            .ok_or_else(|| anyhow::anyhow!("已保存的密码不可用，请重新输入"))
    }

    pub fn resolve_password(&mut self, list: &[Profile]) -> Result<()> {
        self.resolve_password_in(list, file().parent().unwrap())
    }

    fn resolve_password_in(&mut self, list: &[Profile], dir: &Path) -> Result<()> {
        if self.has_saved_password() {
            let mut old = self.saved_profile(list)?.clone();
            old.unlock_in(dir)?;
            self.password = old.password;
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "请输入连接名");
        self.check_nodes()
    }
    pub fn unlock(&mut self) -> Result<()> {
        self.unlock_in(file().parent().unwrap())
    }
    fn unlock_in(&mut self, dir: &Path) -> Result<()> {
        if self.remember && self.needs_password {
            self.password.clear();
            let secret = self
                .encrypted
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("请重新输入一次密码后保存"))?;
            self.password = secret.open(self, dir)?;
        }
        Ok(())
    }
}
pub(crate) fn file() -> PathBuf {
    #[cfg(any(test, feature = "mirror"))]
    return PathBuf::from(".tools/sandbox/profiles.json");
    #[cfg(all(target_os = "macos", not(any(test, feature = "mirror"))))]
    return PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/OCE/profiles.json");
    #[cfg(all(target_os = "windows", not(any(test, feature = "mirror"))))]
    return PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("missing LOCALAPPDATA"))
        .join("OCE/profiles.json");
}
pub(crate) fn create_dir(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir)?;
    Ok(())
}
pub(crate) fn private_dir(dir: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    create_dir(dir)?;
    #[cfg(target_os = "windows")]
    crate::windows::private_dir(dir)?;
    Ok(())
}
pub fn load() -> Result<Vec<Profile>> {
    if !file().try_exists()? {
        return Ok(vec![]);
    }
    let mut profiles: Vec<Profile> = serde_json::from_slice(&fs::read(file())?)?;
    // Older keychain profiles do not have a needs_password field.
    for p in &mut profiles {
        if p.remember {
            p.needs_password = true;
        }
    }
    Ok(profiles)
}
pub fn save(list: &mut Vec<Profile>, p: &Profile, delete: bool) -> Result<()> {
    persist(list, p, delete, file())
}
pub fn save_verified(list: &mut Vec<Profile>, p: &Profile) -> Result<()> {
    persist_inner(list, p, false, file(), true)
}
fn persist(list: &mut Vec<Profile>, p: &Profile, delete: bool, f: PathBuf) -> Result<()> {
    persist_inner(list, p, delete, f, false)
}
fn persist_inner(
    list: &mut Vec<Profile>,
    p: &Profile,
    delete: bool,
    f: PathBuf,
    verified: bool,
) -> Result<()> {
    let mut next = list.clone();
    let index = next.iter().position(|x| x.id == p.id);
    if let Some(i) = index {
        next.remove(i);
    }
    let dir = f.parent().unwrap();
    private_dir(dir)?;
    ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
    if !delete {
        p.validate()?;
        let mut entry = p.clone();
        entry.needs_password = p.needs_password || !p.password.is_empty();
        if entry.remember && p.has_saved_password() {
            let old = p.saved_profile(list)?;
            // Only an unchanged authenticated binding can reuse ciphertext verbatim.
            if Encrypted::same_binding(old, p)? {
                entry.encrypted = old.encrypted.clone();
            } else {
                entry.resolve_password_in(list, dir)?;
                entry.encrypted = Some(Encrypted::seal(&entry, dir, false, false)?);
            }
        } else if entry.remember && !p.password.is_empty() {
            entry.encrypted = Some(Encrypted::seal(
                p,
                dir,
                !list.iter().any(|v| v.encrypted.is_some()),
                verified,
            )?);
        } else {
            entry.remember = false;
            entry.encrypted = None;
        }
        entry.password = String::new();
        next.insert(index.unwrap_or(next.len()), entry);
    }
    atomic_write(&f, &serde_json::to_vec_pretty(&next)?)?;
    *list = next;
    Ok(())
}
#[test]
fn no_password() {
    let mut p = Postgres.new_profile();
    p.password = "mysecret".into();
    assert!(!serde_json::to_string(&p).unwrap().contains("mysecret"));
}

#[test]
fn legacy_modes_and_plaintext_exclusion() {
    for (old, expected) in [
        (serde_json::json!(true), true),
        (serde_json::json!(false), false),
        ("session".into(), false),
        ("keychain".into(), true),
        ("never".into(), false),
    ] {
        let mut data = serde_json::to_value(Postgres.new_profile()).unwrap();
        data["remember"] = old;
        let mut p: Profile = serde_json::from_value(data).unwrap();
        p.password = "test-only".into();
        let saved = serde_json::to_value(p).unwrap();
        assert_eq!(saved["remember"], expected);
        assert!(saved.get("password").is_none());
    }
}

#[test]
fn editing_saved_name_preserves_ciphertext_without_key() -> Result<()> {
    let mut p = Postgres.new_profile();
    let dir = std::env::temp_dir().join(format!("oce-rename-{}", p.id));
    let path = dir.join("profiles.json");
    let mut list = vec![];
    p.password = "fixture".into();
    persist(&mut list, &p, false, path.clone())?;
    let mut draft = list[0].clone();
    let original = serde_json::to_value(&draft.encrypted)?;
    draft.name = "renamed".into();
    fs::rename(dir.join(KEY_FILE), dir.join("locked"))?;
    persist(&mut list, &draft, false, path.clone())?;
    fs::rename(dir.join("locked"), dir.join(KEY_FILE))?;
    let mut saved = serde_json::from_slice::<Vec<Profile>>(&fs::read(&path)?)?.remove(0);
    clear_directory(&dir)?;
    assert!(saved.remember && saved.needs_password && saved.name == "renamed");
    assert_eq!(original, serde_json::to_value(saved.encrypted.take())?);
    Ok(())
}

#[test]
fn editing_saved_endpoint_rebinds_only_after_successful_unlock() -> Result<()> {
    let mut p = Postgres.new_profile();
    let dir = std::env::temp_dir().join(format!("oce-rebind-{}", p.id));
    let path = dir.join("profiles.json");
    let mut list = vec![];
    p.password = "fixture".into();
    persist(&mut list, &p, false, path.clone())?;
    let before = fs::read(&path)?;
    let mut draft = list[0].clone();
    draft.host = "another.test".into();
    fs::rename(dir.join(KEY_FILE), dir.join("locked"))?;
    assert!(persist(&mut list, &draft, false, path.clone()).is_err());
    assert!(list[0].host == p.host && fs::read(&path)? == before);
    fs::rename(dir.join("locked"), dir.join(KEY_FILE))?;
    persist(&mut list, &draft, false, path.clone())?;
    let mut saved = list[0].clone();
    saved.unlock_in(&dir)?;
    assert!(saved.password == p.password && saved.host == draft.host);
    saved.host = p.host;
    assert!(saved.unlock_in(&dir).is_err());
    draft.password = "replacement".into();
    draft.resolve_password_in(&list, &dir)?;
    persist(&mut list, &draft, false, path.clone())?;
    let mut saved = list[0].clone();
    saved.unlock_in(&dir)?;
    assert!(saved.password == "replacement");
    let mut forget = list[0].clone();
    forget.remember = false;
    persist(&mut list, &forget, false, path)?;
    assert!(!list[0].remember && list[0].encrypted.is_none() && list[0].needs_password);
    clear_directory(&dir)
}

#[test]
fn offline_edit_preserves_password_prompt_and_rejects_invalid_nodes() -> Result<()> {
    let mut p = Postgres.new_profile();
    let dir = std::env::temp_dir().join(format!("oce-offline-{}", p.id));
    let path = dir.join("profiles.json");
    let mut list = Vec::new();
    p.needs_password = true;
    p.remember = false;
    persist(&mut list, &p, false, path.clone())?;
    assert!(list[0].needs_password && !list[0].remember);
    let before = fs::read(&path)?;
    p.port = 0;
    assert!(persist(&mut list, &p, false, path.clone()).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(list[0].port, 5432);
    clear_directory(&dir)
}

#[test]
fn credential_lifecycle() -> Result<()> {
    let mut p = Postgres.new_profile();
    let dir = std::env::temp_dir().join(format!("oce-lifecycle-{}", p.id));
    let path = dir.join("profiles.json");
    let mut profiles = vec![];
    assert!(p.remember);
    p.password = "test-only".into();
    for mode in [true, false, true, false] {
        p.remember = mode;
        persist(&mut profiles, &p, false, path.clone())?;
        assert!(profiles[0].password.is_empty());
        assert_eq!(profiles[0].encrypted.is_some(), mode);
        let json = fs::read_to_string(&path)?;
        assert!(!json.contains("test-only"));
        let mut restarted = serde_json::from_str::<Vec<Profile>>(&json)?.remove(0);
        assert_eq!(restarted.remember, mode);
        assert!(restarted.needs_password);
        restarted.unlock_in(&dir)?;
        if mode {
            assert!(restarted.password == p.password);
        }
        assert_eq!(restarted.password.is_empty(), !mode);
    }
    p.remember = true;
    persist(&mut profiles, &p, false, path.clone())?;
    persist(&mut profiles, &p, true, path.clone())?;
    assert!(profiles.is_empty());
    assert_eq!(fs::read_to_string(path)?, "[]");
    clear_directory(&dir)?;
    Ok(())
}

pub fn clear_local_data() -> Result<()> {
    let path = file();
    let dir = path.parent().unwrap();
    crate::local_password::remove_master(dir)?;
    clear_directory(dir)
}
fn clear_directory(dir: &std::path::Path) -> Result<()> {
    if dir.try_exists()? {
        ensure!(
            !dir.is_symlink() && dir.is_dir(),
            "配置目录异常，已停止清理"
        );
    }
    if !dir.try_exists()? {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    private_dir(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let temporary = name
            .strip_prefix("profiles.")
            .or_else(|| name.strip_prefix("favorites."))
            .or_else(|| name.strip_prefix("history."))
            .or_else(|| name.strip_prefix("sidebar."))
            .or_else(|| name.strip_prefix("shortcut."))
            .or_else(|| name.strip_prefix("mcp-permissions."))
            .or_else(|| name.strip_prefix("guard-codex."))
            .or_else(|| name.strip_prefix("guard-claude."))
            .or_else(|| name.strip_prefix("guard-agy."))
            .and_then(|s| s.strip_suffix(".tmp"))
            .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
        if name == "profiles.json"
            || name == "favorites.json"
            || name == "history.json"
            || name == KEY_FILE
            || matches!(
                name.as_ref(),
                "guard-codex.json" | "guard-claude.json" | "guard-agy.json"
            )
            || name == "theme"
            || name == "menu-hidden"
            || name == "sidebar.json"
            || name == "shortcut.json"
            || name == "mcp-permissions.json"
            || temporary
        {
            fs::remove_file(entry.path())?;
        }
    }
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}
#[test]
fn cleanup_is_scoped_and_repeatable() -> Result<()> {
    let mut p = Postgres.new_profile();
    p.password = "test-only".into();
    let dir = std::env::temp_dir().join(format!("oce-test-{}", p.id));
    persist(&mut vec![], &p, false, dir.join("profiles.json"))?;
    fs::write(dir.join("profiles.432.tmp"), "")?;
    fs::write(dir.join("history.json"), "[]")?;
    fs::write(dir.join("history.432.tmp"), "")?;
    fs::write(dir.join("favorites.json"), "[]")?;
    fs::write(dir.join("favorites.432.tmp"), "")?;
    fs::write(dir.join("theme"), "dark")?;
    fs::write(dir.join("menu-hidden"), "")?;
    fs::write(dir.join("sidebar.json"), "[]")?;
    fs::write(dir.join("sidebar.432.tmp"), "")?;
    fs::write(dir.join("shortcut.json"), "")?;
    fs::write(dir.join("mcp-permissions.json"), "{}")?;
    fs::write(dir.join("mcp-permissions.432.tmp"), "")?;
    fs::write(dir.join("notes"), "keep")?;
    clear_directory(&dir)?;
    assert!(!dir.join(KEY_FILE).exists());
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    assert_eq!(fs::read_to_string(dir.join("notes"))?, "keep");
    fs::remove_file(dir.join("notes"))?;
    clear_directory(&dir)?;
    clear_directory(&dir)?;
    assert!(!dir.exists());
    Ok(())
}

pub fn load_theme() -> Option<eframe::egui::Theme> {
    use eframe::egui::Theme;
    match fs::read_to_string(file().with_file_name("theme"))
        .ok()?
        .as_str()
    {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}
#[cfg(target_os = "windows")]
pub fn save_theme(theme: eframe::egui::Theme) -> Result<()> {
    let path = file().with_file_name("theme");
    private_dir(path.parent().unwrap())?;
    atomic_write(
        &path,
        if theme == eframe::egui::Theme::Dark {
            b"dark"
        } else {
            b"light"
        },
    )
}
#[cfg(target_os = "macos")]
pub fn save_theme(theme: eframe::egui::Theme) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let path = file().with_file_name("theme");
    fs::create_dir_all(path.parent().unwrap())?;
    let mut out = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)?;
    out.write_all(if theme == eframe::egui::Theme::Dark {
        b"dark"
    } else {
        b"light"
    })?;
    Ok(())
}

#[test]
fn remembered_password_survives_without_keychain() -> Result<()> {
    #[cfg(target_os = "macos")]
    use std::os::unix::fs::PermissionsExt;
    let mut p = Postgres.new_profile();
    let dir = std::env::temp_dir().join(format!("oce-local-{}", p.id));
    let path = dir.join("profiles.json");
    p.password = "test-only".into();
    persist(&mut vec![], &p, false, path.clone())?;
    assert!(dir.join(KEY_FILE).exists());
    let bytes = fs::read(&path)?;
    let mut loaded = serde_json::from_slice::<Vec<Profile>>(&bytes)?.remove(0);
    loaded.unlock_in(&dir)?;
    assert!(loaded.password == p.password);
    loaded.cluster.extra.push(crate::nodes::Node {
        host: "backup".into(),
        port: 5432,
    });
    assert!(loaded.unlock_in(&dir).is_err());
    loaded.cluster.extra.clear();
    loaded.host = "other".into();
    assert!(loaded.unlock_in(&dir).is_err() && loaded.password.is_empty());
    persist(&mut vec![], &p, false, path.clone())?;
    assert!(fs::read(&path)? != bytes);
    let mut damaged = serde_json::from_slice::<serde_json::Value>(&bytes)?;
    damaged[0]["encrypted"]["ciphertext"][0] =
        serde_json::json!(damaged[0]["encrypted"]["ciphertext"][0].as_u64().unwrap() ^ 1);
    let mut invalid: Profile = serde_json::from_value(damaged[0].clone())?;
    assert!(invalid.unlock_in(&dir).is_err());
    p.import_nodes("primary:5432,backup:5433")?;
    persist(&mut vec![], &p, false, path.clone())?;
    let mut cluster = serde_json::from_slice::<Vec<Profile>>(&fs::read(&path)?)?.remove(0);
    cluster.unlock_in(&dir)?;
    assert!(cluster.password == p.password);
    cluster.cluster.extra[0].port += 1;
    assert!(cluster.unlock_in(&dir).is_err());
    for file in [&path, &dir.join("password.key")] {
        #[cfg(target_os = "windows")]
        crate::windows::verify(&fs::File::open(file)?)?;
        #[cfg(target_os = "macos")]
        assert_eq!(fs::metadata(file)?.permissions().mode() & 0o777, 0o600);
    }
    clear_directory(&dir)?;
    Ok(())
}

pub fn menu_enabled() -> bool {
    !file().with_file_name("menu-hidden").exists()
}
pub fn set_menu_enabled(enabled: bool) -> Result<()> {
    let path = file().with_file_name("menu-hidden");
    if enabled {
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
    } else {
        private_dir(path.parent().unwrap())?;
        fs::File::create_new(path)?;
    }
    Ok(())
}

pub(crate) fn new_file(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(target_os = "windows")]
    options.read(true);
    Ok(options.write(true).create_new(true).open(path)?)
}

pub(crate) fn atomic_write(f: &Path, data: &[u8]) -> Result<()> {
    let temp = f.with_extension(format!("{}.tmp", std::process::id()));
    use std::io::Write;
    let mut output = new_file(&temp)?;
    let save = (|| -> Result<()> {
        output.write_all(data)?;
        output.sync_all()?;
        fs::rename(&temp, f)?;
        Ok(())
    })();
    if save.is_err() {
        let _ = fs::remove_file(&temp);
    }
    save
}

pub(crate) fn load_sidebar(dir: &Path) -> Result<Vec<Engine>> {
    let mut options = fs::OpenOptions::new();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if dir.try_exists()? {
            private_dir(dir)?;
        }
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let input = options.read(true).open(dir.join("sidebar.json"))?;
    #[cfg(target_os = "windows")]
    crate::windows::verify(&input)?;
    Ok(serde_json::from_reader(input)?)
}

pub(crate) fn save_sidebar(dir: &Path, collapsed: &[Engine]) -> Result<()> {
    private_dir(dir)?;
    ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
    atomic_write(&dir.join("sidebar.json"), &serde_json::to_vec(collapsed)?)
}

#[test]
fn sidebar_settings_round_trip_in_private_directory() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oce 连接分组 {}", Postgres.new_profile().id));
    save_sidebar(&dir, &[Postgres, MongoDB])?;
    assert_eq!(load_sidebar(&dir)?, [Postgres, MongoDB]);
    save_sidebar(&dir, &[ClickHouse])?;
    assert_eq!(load_sidebar(&dir)?, [ClickHouse]);
    #[cfg(target_os = "windows")]
    {
        let path = dir.join("sidebar.json");
        crate::windows::verify(&fs::File::open(&path)?)?;
        let status = std::process::Command::new("icacls.exe")
            .arg(&path)
            .args(["/grant", "*S-1-1-0:R"])
            .status()?;
        assert!(status.success());
        assert!(load_sidebar(&dir).is_err());
    }
    clear_directory(&dir)?;
    assert!(!dir.exists());
    Ok(())
}

pub fn load_shortcut() -> Result<crate::shortcut::Bindings> {
    let path = file().with_file_name("shortcut.json");
    if !path.try_exists()? {
        return Ok(Default::default());
    }
    let value: crate::shortcut::Bindings = serde_json::from_slice(&fs::read(path)?)?;
    value.validate().map_err(anyhow::Error::msg)?;
    Ok(value)
}
pub fn save_shortcut(value: &crate::shortcut::Bindings) -> Result<()> {
    let path = file().with_file_name("shortcut.json");
    let dir = path.parent().unwrap();
    private_dir(dir)?;
    ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
    atomic_write(&path, &serde_json::to_vec(&value)?)
}

#[test]
fn profiles_created_in_quick_succession_have_distinct_ids() {
    let mut ids = std::collections::HashSet::new();
    for engine in [Postgres, ClickHouse, MongoDB, TDengine]
        .into_iter()
        .cycle()
        .take(1024)
    {
        let id = engine.new_profile().id;
        assert!(ids.insert(id.clone()), "duplicate connection id {id}");
    }
}
