use crate::config::Profile;
use anyhow::{Result, anyhow, ensure};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use zeroize::Zeroizing;

pub const KEY_FILE: &str = "password.key";

#[derive(Clone, Serialize, Deserialize)]
pub struct Encrypted {
    // Legacy ciphertext always uses the first entry in password.key.
    #[serde(default, skip_serializing_if = "first_slot")]
    slot: usize,
    nonce: [u8; 12],
    ciphertext: Vec<u8>,
}

fn first_slot(slot: &usize) -> bool {
    *slot == 0
}

fn random(bytes: &mut [u8]) -> Result<()> {
    SystemRandom::new()
        .fill(bytes)
        .map_err(|_| anyhow!("无法生成随机数"))
}

type Material = Zeroizing<[u8; 32]>;
#[cfg(target_os = "windows")]
const PREFIX: &[u8] = b"OCE-wincred-v1:";
#[cfg(target_os = "windows")]
pub const VAULT_NAME: &str = "Windows 凭据管理器";
#[cfg(target_os = "macos")]
pub const VAULT_NAME: &str = "macOS 钥匙串";
#[cfg(target_os = "macos")]
const PREFIX: &[u8] = b"OCE-keychain-v1:";
trait Store {
    fn add(&mut self, id: &str, bytes: &[u8]) -> Result<()>;
    fn read(&mut self, id: &str) -> Result<Material>;
    fn remove(&mut self, id: &str) -> Result<()>;
}

#[cfg(all(target_os = "macos", not(any(test, feature = "mirror"))))]
mod native {
    use super::*;
    use security_framework::os::macos::keychain::SecKeychain;
    // Deliberately distinct from the legacy per-connection service.
    const SERVICE: &str = "local.oce.master.v1";
    pub struct Vault;
    impl Store for Vault {
        fn add(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
            // Add only. Never replace an existing entry or broaden the system ACL.
            SecKeychain::default()?.add_generic_password(SERVICE, id, bytes)?;
            Ok(())
        }
        fn read(&mut self, id: &str) -> Result<Material> {
            let (data, _) = SecKeychain::default()?.find_generic_password(SERVICE, id)?;
            ensure!(data.len() == 32, "钥匙串主密钥长度错误");
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(data.as_ref());
            Ok(key)
        }
        fn remove(&mut self, id: &str) -> Result<()> {
            match security_framework::passwords::delete_generic_password(SERVICE, id) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == -25300 => Ok(()),
                Err(e) => Err(e.into()),
            }
        }
    }
}
#[cfg(all(target_os = "macos", not(any(test, feature = "mirror"))))]
use native::Vault;
#[cfg(all(target_os = "windows", not(any(test, feature = "mirror"))))]
mod windows;
#[cfg(all(target_os = "windows", not(any(test, feature = "mirror"))))]
use windows::Vault;

#[cfg(any(test, feature = "mirror"))]
struct Vault;
#[cfg(any(test, feature = "mirror"))]
impl Store for Vault {
    fn add(&mut self, _: &str, _: &[u8]) -> Result<()> {
        anyhow::bail!("隔离版不访问系统凭据")
    }
    fn read(&mut self, _: &str) -> Result<Material> {
        anyhow::bail!("隔离版不访问系统凭据")
    }
    fn remove(&mut self, _: &str) -> Result<()> {
        anyhow::bail!("隔离版不访问系统凭据")
    }
}

// Connection edits, saves and unlocks run on the UI thread. Keep only its
// current key, and let Zeroizing wipe it on replacement or thread teardown.
thread_local! {
    static SESSION: std::cell::RefCell<Session<Vault>> =
        const { std::cell::RefCell::new(Session::new(Vault)) };
}

struct Session<S> {
    store: S,
    cached: Option<(String, Material)>,
}

impl<S> Session<S> {
    const fn new(store: S) -> Self {
        Self {
            store,
            cached: None,
        }
    }
}

impl<S: Store> Store for Session<S> {
    fn add(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        // Installation must always read back the newly stored key.
        self.cached = None;
        self.store.add(id, bytes)
    }

    fn read(&mut self, id: &str) -> Result<Material> {
        if let Some((current, key)) = &self.cached
            && current == id
        {
            return Ok(key.clone());
        }
        self.cached = None;
        let key = self.store.read(id)?;
        self.cached = Some((id.to_owned(), key.clone()));
        Ok(key)
    }

    fn remove(&mut self, id: &str) -> Result<()> {
        self.cached = None;
        self.store.remove(id)
    }
}

enum Source {
    Local(Material),
    Keychain(Vec<String>),
}

fn source(dir: &Path) -> Result<Option<Source>> {
    #[cfg(target_os = "windows")]
    if dir.try_exists()? {
        crate::config::private_dir(dir)?;
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut input = match options.read(true).open(dir.join(KEY_FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let meta = input.metadata()?;
    ensure!(meta.is_file(), "密钥文件类型异常");
    #[cfg(target_os = "windows")]
    crate::windows::verify(&input)?;
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(meta.permissions().mode() & 0o077 == 0, "密钥文件权限异常");
    }
    if meta.len() == 32 {
        let mut key = Zeroizing::new([0; 32]);
        input.read_exact(&mut key[..])?;
        ensure!(!key.starts_with(PREFIX), "主密钥索引不完整");
        return Ok(Some(Source::Local(key)));
    }
    ensure!(
        (PREFIX.len() + 32..=65536).contains(&(meta.len() as usize)),
        "密钥文件格式错误"
    );
    let mut bytes = vec![0; meta.len() as usize];
    input.read_exact(&mut bytes)?;
    let ids = bytes
        .strip_prefix(PREFIX)
        .ok_or_else(|| anyhow!("主密钥索引损坏"))?;
    let ids = std::str::from_utf8(ids)?
        .split(':')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    ensure!(
        ids.iter()
            .all(|id| id.len() == 32 && id.as_bytes().iter().all(u8::is_ascii_hexdigit)),
        "主密钥索引损坏"
    );
    Ok(Some(Source::Keychain(ids)))
}

enum Install<'a> {
    New,
    Migrate,
    Append(&'a [String]),
}

// Publish only after a fresh readback. Append never changes an older slot.
fn install(dir: &Path, store: &mut impl Store, key: &Material, mode: Install<'_>) -> Result<()> {
    let mut bytes = [0; 16];
    random(&mut bytes)?;
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    store.add(&id, &key[..])?;
    let result = (|| -> Result<()> {
        ensure!(store.read(&id)?[..] == key[..], "系统凭据回读校验失败");
        let path = dir.join(KEY_FILE);
        let marker = [PREFIX, id.as_bytes()].concat();
        if let Install::Append(previous) = mode {
            ensure!(
                matches!(source(dir)?, Some(Source::Keychain(ref ids)) if ids == previous),
                "主密钥已变更，请重新打开"
            );
            let marker = [PREFIX, previous.join(":").as_bytes(), b":", id.as_bytes()].concat();
            ensure!(marker.len() <= 65536, "主密钥索引已满");
            crate::config::atomic_write(&path, &marker)?;
        } else if matches!(mode, Install::New) {
            let mut file = crate::config::new_file(&path)?;
            let write = (|| -> Result<()> {
                #[cfg(target_os = "windows")]
                crate::windows::verify(&file)?;
                file.write_all(&marker)?;
                file.sync_all()?;
                Ok(())
            })();
            if let Err(e) = write {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(e);
            }
        } else {
            ensure!(
                matches!(source(dir)?,Some(Source::Local(ref current)) if current[..]==key[..]),
                "主密钥已变更，请重新打开"
            );
            crate::config::atomic_write(&path, &marker)?;
        }
        Ok(())
    })();
    if result.is_err() && store.remove(&id).is_err() {
        anyhow::bail!("主密钥切换失败，系统凭据中可能留下未使用的条目")
    }
    result
}

fn migrate(dir: &Path, store: &mut impl Store, profiles: &[Profile]) -> Result<()> {
    ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
    let Some(Source::Local(key)) = source(dir)? else {
        anyhow::bail!("没有需要迁移的本地密钥")
    };
    verify_profiles(profiles, &key)?;
    install(dir, store, &key, Install::Migrate)
}
pub fn migrate_local() -> Result<()> {
    let profiles = crate::config::load()?;
    SESSION.with_borrow_mut(|session| {
        migrate(crate::config::file().parent().unwrap(), session, &profiles)
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Empty,
    File,
    Keychain,
}
pub fn mode() -> Result<Mode> {
    Ok(match source(crate::config::file().parent().unwrap())? {
        None => Mode::Empty,
        Some(Source::Local(_)) => Mode::File,
        Some(Source::Keychain(_)) => Mode::Keychain,
    })
}
fn verify_profiles(profiles: &[Profile], key: &Material) -> Result<()> {
    for p in profiles {
        if let Some(encrypted) = p.encrypted.as_ref() {
            let _plain = Zeroizing::new(encrypted.open_with(p, cipher(key)?)?);
        }
    }
    Ok(())
}
pub fn verify_protected() -> Result<()> {
    let profiles = crate::config::load()?;
    match source(crate::config::file().parent().unwrap())? {
        Some(Source::Local(_)) => anyhow::bail!("请先迁移本地主密钥"),
        // Restoring directory access requires fresh proof of Keychain access.
        Some(Source::Keychain(ids)) => {
            let mut vault = Session::new(Vault);
            for p in &profiles {
                if let Some(secret) = &p.encrypted {
                    let id = ids
                        .get(secret.slot)
                        .ok_or_else(|| anyhow!("主密钥索引无效"))?;
                    let _plain = Zeroizing::new(secret.open_with(p, cipher(&vault.read(id)?)?)?);
                }
            }
            vault.read(ids.last().unwrap())?;
        }
        None => ensure!(
            !profiles.iter().any(|p| p.encrypted.is_some()),
            "找不到已保存密码的主密钥"
        ),
    }
    Ok(())
}
pub fn remove_master(dir: &Path) -> Result<()> {
    ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
    if let Some(Source::Keychain(ids)) = source(dir)? {
        for id in ids {
            SESSION.with_borrow_mut(|session| session.remove(&id))?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
pub(crate) struct KeychainUnavailable;

#[cfg(target_os = "macos")]
impl std::fmt::Display for KeychainUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("无法读取原密码，请重新输入数据库密码并选择「保存并连接」。")
    }
}

// Only ordinary password operations are silent. Explicit migration and
// credential management retain their separate authorization checks.
#[cfg(all(target_os = "macos", any(test, not(feature = "mirror"))))]
fn without_keychain_ui<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    use anyhow::Context;
    use security_framework::os::macos::keychain::SecKeychain;
    let _guard = if SecKeychain::user_interaction_allowed().context(KeychainUnavailable)? {
        Some(SecKeychain::disable_user_interaction().context(KeychainUnavailable)?)
    } else {
        None
    };
    operation()
}

#[derive(Clone, Copy)]
enum Purpose {
    Open(usize),
    Save { create: bool, verified: bool },
}

#[cfg(test)]
fn load(dir: &Path, create: bool, store: &mut impl Store) -> Result<LessSafeKey> {
    Ok(select_key(
        dir,
        Purpose::Save {
            create,
            verified: false,
        },
        store,
    )?
    .1)
}

fn select_key(
    dir: &Path,
    purpose: Purpose,
    store: &mut impl Store,
) -> Result<(usize, LessSafeKey)> {
    let mut slot = 0;
    let material = match source(dir)? {
        Some(Source::Keychain(ids)) => {
            slot = match purpose {
                Purpose::Open(index) => index,
                Purpose::Save { .. } => ids.len() - 1,
            };
            let id = ids.get(slot).ok_or_else(|| anyhow!("主密钥索引无效"))?;
            match store.read(id) {
                Ok(key) => key,
                Err(_)
                    if cfg!(target_os = "macos")
                        && matches!(purpose, Purpose::Save { verified: true, .. }) =>
                {
                    let mut key = Zeroizing::new([0; 32]);
                    random(&mut key[..])?;
                    install(dir, store, &key, Install::Append(&ids))
                        .map_err(|_| anyhow!("未能静默保存新密钥，原密码已保留。"))?;
                    slot = ids.len();
                    key
                }
                #[cfg(target_os = "macos")]
                Err(e) => return Err(e.context(KeychainUnavailable)),
                #[cfg(target_os = "windows")]
                Err(e) => return Err(anyhow!("{VAULT_NAME}主密钥不可用，未替换原密钥。{e}")),
            }
        }
        Some(Source::Local(key)) => {
            ensure!(
                !matches!(purpose,Purpose::Open(i) if i!=0),
                "主密钥索引无效"
            );
            key
        }
        None => {
            ensure!(
                matches!(purpose, Purpose::Save { create: true, .. }),
                "找不到主密钥文件"
            );
            let mut key = Zeroizing::new([0; 32]);
            random(&mut key[..])?;
            install(dir, store, &key, Install::New)?;
            key
        }
    };
    Ok((slot, cipher(&material)?))
}
fn cipher(material: &Material) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::AES_256_GCM, &material[..])
            .map_err(|_| anyhow!("本地主密钥无效"))?,
    ))
}

fn key(dir: &Path, purpose: Purpose) -> Result<(usize, LessSafeKey)> {
    // The mirror and legacy fixtures use disposable file keys, never the login keychain.
    #[cfg(any(test, feature = "mirror"))]
    if matches!(purpose, Purpose::Save { create: true, .. }) && source(dir)?.is_none() {
        let mut key = Zeroizing::new([0; 32]);
        random(&mut key[..])?;
        let mut file = crate::config::new_file(&dir.join(KEY_FILE))?;
        #[cfg(target_os = "windows")]
        crate::windows::verify(&file)?;
        file.write_all(&key[..])?;
    }
    let load_key = || SESSION.with_borrow_mut(|session| select_key(dir, purpose, session));
    #[cfg(all(target_os = "macos", not(any(test, feature = "mirror"))))]
    return without_keychain_ui(load_key);
    #[cfg(any(test, feature = "mirror", target_os = "windows"))]
    load_key()
}
// A copied ciphertext must not be usable for a different server or account.
fn binding(p: &Profile) -> Result<Aad<Vec<u8>>> {
    let mut bytes = serde_json::to_vec(&(
        "oce/local/v1",
        &p.id,
        p.engine,
        &p.host,
        p.port,
        &p.user,
        &p.auth,
        &p.db,
        p.tls,
        p.ws,
    ))?;
    if !p.cluster.empty() {
        serde_json::to_writer(&mut bytes, &p.cluster)?;
    }
    Ok(Aad::from(bytes))
}

impl Encrypted {
    pub fn same_binding(old: &Profile, draft: &Profile) -> Result<bool> {
        Ok(binding(old)?.as_ref() == binding(draft)?.as_ref())
    }

    pub fn seal(p: &Profile, dir: &Path, create: bool, verified: bool) -> Result<Self> {
        Self::seal_with(p, key(dir, Purpose::Save { create, verified })?)
    }
    fn seal_with(p: &Profile, (slot, cipher): (usize, LessSafeKey)) -> Result<Self> {
        let mut nonce = [0; 12];
        random(&mut nonce)?;
        let mut ciphertext = p.password.as_bytes().to_vec();
        cipher
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                binding(p)?,
                &mut ciphertext,
            )
            .map_err(|_| anyhow!("密码加密失败"))?;
        Ok(Self {
            slot,
            nonce,
            ciphertext,
        })
    }
    pub fn open(&self, p: &Profile, dir: &Path) -> Result<String> {
        self.open_with(p, key(dir, Purpose::Open(self.slot))?.1)
    }
    fn open_with(&self, p: &Profile, cipher: LessSafeKey) -> Result<String> {
        let mut bytes = Zeroizing::new(self.ciphertext.clone());
        let plain = cipher
            .open_in_place(
                Nonce::assume_unique_for_key(self.nonce),
                binding(p)?,
                &mut bytes,
            )
            .map_err(|_| anyhow!("本地密码校验失败"))?;
        Ok(std::str::from_utf8(plain)?.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Engine::Postgres;

    #[derive(Default)]
    struct MockStore {
        values: std::collections::HashMap<String, Material>,
        fail_read: bool,
        reads: usize,
    }
    impl Store for MockStore {
        fn add(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(bytes);
            ensure!(
                self.values.insert(id.to_string(), key).is_none(),
                "duplicate"
            );
            Ok(())
        }
        fn read(&mut self, id: &str) -> Result<Material> {
            self.reads += 1;
            ensure!(!self.fail_read, "denied");
            self.values
                .get(id)
                .cloned()
                .ok_or_else(|| anyhow!("not found"))
        }
        fn remove(&mut self, id: &str) -> Result<()> {
            self.values.remove(id);
            Ok(())
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn silent_keychain_scope_restores_interaction_after_error() -> Result<()> {
        use security_framework::os::macos::keychain::SecKeychain;
        let before = SecKeychain::user_interaction_allowed()?;
        let result: Result<()> = without_keychain_ui(|| {
            assert!(!SecKeychain::user_interaction_allowed()?);
            without_keychain_ui(|| Ok(()))?;
            assert!(!SecKeychain::user_interaction_allowed()?);
            anyhow::bail!("simulated denial")
        });
        assert_eq!(result.unwrap_err().to_string(), "simulated denial");
        assert_eq!(SecKeychain::user_interaction_allowed()?, before);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn silent_keychain_failure_uses_only_the_current_connection() -> Result<()> {
        use crate::{App, db::Grid};
        use eframe::egui::*;
        let mut p = Postgres.new_profile();
        let dir = std::env::temp_dir().join(format!("oce-silent-{}", p.id));
        crate::config::private_dir(&dir)?;
        let mut store = MockStore::default();
        load(&dir, true, &mut store)?;
        let marker = fs::read(dir.join(KEY_FILE))?;
        store.fail_read = true;
        let error = load(&dir, false, &mut store).err().unwrap();
        p.needs_password = true;
        p.encrypted = Some(Encrypted {
            slot: 0,
            nonce: [1; 12],
            ciphertext: vec![2; 32],
        });
        let c = Context::default();
        let mut app = App::new(&c);
        app.list = vec![p.clone()];
        let before = serde_json::to_vec(&app.list)?;
        app.unlock_failed(&p, error);
        assert!(app.draft.is_some(), "expected a database password prompt");
        let _ = c.run(RawInput::default(), |c| app.dialog(c));
        let frame = c.run(RawInput::default(), |c| app.dialog(c));
        let labels = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(labels.iter().any(|s| s.contains("仅本次")));
        assert!(labels.contains(&"验证成功后记住密码"));
        let mut draft = app.draft.take().unwrap();
        assert!(!draft.remember);
        draft.password = "temporary-fixture".into();
        app.commit_verified(&c, &draft, Grid::default())?;
        assert_eq!(app.sessions.open[&p.id].profile.password, draft.password);
        app.disconnect(&p.id);
        assert!(app.list[0].password.is_empty());
        assert_eq!(before, serde_json::to_vec(&app.list)?);
        assert_eq!(marker, fs::read(dir.join(KEY_FILE))?);
        fs::remove_file(dir.join(KEY_FILE))?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn editor_toggles_password_in_place_and_hides_on_blur() {
        use eframe::egui::*;
        let c = Context::default();
        let mut app = crate::App::new(&c);
        let mut p = Postgres.new_profile();
        p.password = "preview-fixture".into();
        app.edit(p);
        #[cfg(target_os = "macos")]
        app.profile_error(anyhow!(KeychainUnavailable));
        let mut render = |events| {
            c.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |c| app.dialog(c),
            )
        };
        render(vec![]);
        render(vec![]);
        let frame = render(vec![]);
        let find = |f: &FullOutput, label: &str| {
            f.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        #[cfg(target_os = "macos")]
        assert!(find(&frame, "授权钥匙串").is_none());
        assert!(find(&frame, "preview-fixture").is_none());
        render(vec![]);
        let pos = c
            .read_response(Id::new("password-eye"))
            .expect("password eye")
            .rect
            .center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut click = || {
            render(vec![Event::PointerMoved(pos), press(true)]);
            render(vec![press(false)]);
            render(vec![])
        };
        let plain = find(&click(), "preview-fixture").expect("shown after click");
        assert!((plain.y - pos.y).abs() < 4. && plain.x < pos.x);
        assert!(find(&click(), "preview-fixture").is_none());
        assert!(find(&click(), "preview-fixture").is_some());
        let blurred = c.run(
            RawInput {
                focused: false,
                ..Default::default()
            },
            |c| app.dialog(c),
        );
        assert!(find(&blurred, "preview-fixture").is_none());
        let focused = c.run(RawInput::default(), |c| app.dialog(c));
        assert!(find(&focused, "preview-fixture").is_none());
        assert_eq!(app.draft.unwrap().password, "preview-fixture");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn verified_recovery_survives_restart_and_keeps_old_connections() -> Result<()> {
        let mut p = Postgres.new_profile();
        let dir = std::env::temp_dir().join(format!("oce-recover-{}", p.id));
        crate::config::private_dir(&dir)?;
        let path = dir.join(KEY_FILE);
        let mut store = MockStore::default();
        let save = Purpose::Save {
            create: false,
            verified: true,
        };
        p.password = "older-fixture".into();
        let old = Encrypted::seal_with(&p, (0, load(&dir, true, &mut store)?))?;
        let marker = fs::read(&path)?;
        let original = std::mem::take(&mut store.values);
        assert!(select_key(&dir, Purpose::Open(0), &mut store).is_err());
        assert!(load(&dir, false, &mut store).is_err());
        store.fail_read = true;
        assert!(select_key(&dir, save, &mut store).is_err());
        assert!(store.values.is_empty());
        assert_eq!(fs::read(&path)?, marker);
        store.fail_read = false;
        let mut recovered = Postgres.new_profile();
        recovered.password = "replacement-fixture".into();
        let new = Encrypted::seal_with(&recovered, select_key(&dir, save, &mut store)?)?;
        assert_eq!(new.slot, 1);
        assert_eq!(select_key(&dir, save, &mut store)?.0, 1);
        assert_eq!(store.values.len(), 1);
        assert!(fs::read(&path)?.starts_with(&marker));
        let mut restarted = Session::new(store);
        let saved: Encrypted = serde_json::from_slice(&serde_json::to_vec(&new)?)?;
        let (_, key) = select_key(&dir, Purpose::Open(saved.slot), &mut restarted)?;
        assert!(saved.open_with(&recovered, key)? == recovered.password);
        assert!(select_key(&dir, Purpose::Open(0), &mut restarted).is_err());
        restarted.store.values.extend(original);
        let (_, key) = select_key(&dir, Purpose::Open(old.slot), &mut restarted)?;
        assert!(old.open_with(&p, key)? == p.password);
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn repeated_loads_read_keychain_once_per_session() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("oce-session-{}", Postgres.new_profile().id));
        crate::config::private_dir(&dir)?;
        let mut store = Session::new(MockStore::default());
        load(&dir, true, &mut store)?;
        load(&dir, false, &mut store)?;
        load(&dir, true, &mut store)?;
        assert_eq!(store.store.reads, 1);
        let mut next = Session::new(store.store);
        load(&dir, false, &mut next)?;
        load(&dir, true, &mut next)?;
        assert_eq!(next.store.reads, 2);
        fs::remove_file(dir.join(KEY_FILE))?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn session_retries_denials_and_forgets_replaced_or_removed_keys() -> Result<()> {
        let mut session = Session::new(MockStore::default());
        session.add("first", &[1; 32])?;
        session.store.fail_read = true;
        assert!(session.read("first").is_err());
        session.store.fail_read = false;
        assert!(session.read("first")?[0] == 1);
        assert!(session.read("unknown").is_err());
        session.store.fail_read = true;
        assert!(session.read("first").is_err());
        session.store.fail_read = false;
        session.read("first")?;
        session.remove("first")?;
        assert!(session.read("first").is_err());
        Ok(())
    }

    #[test]
    fn fresh_master_requires_verified_storage() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("oce-new-{}", Postgres.new_profile().id));
        crate::config::private_dir(&dir)?;
        let path = dir.join(KEY_FILE);
        let mut store = MockStore {
            fail_read: true,
            ..Default::default()
        };
        assert!(load(&dir, true, &mut store).is_err());
        assert!(!path.exists() && store.values.is_empty());
        store.fail_read = false;
        load(&dir, true, &mut store)?;
        let marker = fs::read(&path)?;
        load(&dir, true, &mut store)?;
        assert!(marker.starts_with(PREFIX) && store.values.len() == 1);
        fs::write(&path, &marker[..32])?;
        assert!(load(&dir, true, &mut store).is_err());
        assert_eq!(store.values.len(), 1);
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn unavailable_windows_credential_keeps_saved_key_and_reports_failure() -> Result<()> {
        let p = Postgres.new_profile();
        let dir = std::env::temp_dir().join(format!("oce-wincred-{}", p.id));
        crate::config::private_dir(&dir)?;
        let mut store = MockStore::default();
        load(&dir, true, &mut store)?;
        let marker = fs::read(dir.join(KEY_FILE))?;
        store.fail_read = true;
        let error = load(&dir, false, &mut store).err().unwrap();
        assert!(error.to_string().contains(VAULT_NAME));
        let mut app = crate::App::new(&eframe::egui::Context::default());
        app.unlock_failed(&p, error);
        assert_eq!(app.sessions.status(&p.id), crate::sessions::Status::Failed);
        assert!(app.draft.is_none() && app.login.is_none());
        assert_eq!(marker, fs::read(dir.join(KEY_FILE))?);
        assert_eq!(store.values.len(), 1);
        fs::remove_file(dir.join(KEY_FILE))?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn rejects_shared_key_before_accessing_credentials() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("oce 凭据 {}", Postgres.new_profile().id));
        crate::config::private_dir(&dir)?;
        let mut store = MockStore::default();
        load(&dir, true, &mut store)?;
        let path = dir.join(KEY_FILE);
        store.fail_read = true;
        assert!(
            select_key(
                &dir,
                Purpose::Save {
                    create: false,
                    verified: true
                },
                &mut store
            )
            .is_err()
        );
        assert_eq!(store.values.len(), 1);
        store.fail_read = false;
        let original = fs::read(&path)?;
        let status = std::process::Command::new("icacls.exe")
            .arg(&path)
            .args(["/grant", "*S-1-1-0:R"])
            .status()?;
        assert!(status.success());
        let reads = store.reads;
        assert!(load(&dir, true, &mut store).is_err());
        assert_eq!(reads, store.reads);
        assert_eq!(fs::read(&path)?, original);
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn migration_is_atomic_and_does_not_rewrite_ciphertext() -> Result<()> {
        let mut p = Postgres.new_profile();
        p.password = "test-only".into();
        let dir = std::env::temp_dir().join(format!("oce 密钥 {}", p.id));
        crate::config::private_dir(&dir)?;
        let path = dir.join(KEY_FILE);
        let secret = Encrypted::seal(&p, &dir, true, false)?;
        let original = Zeroizing::new(fs::read(&path)?);
        p.encrypted = Some(secret.clone());
        let mut store = MockStore::default();
        p.host.push('x');
        assert!(migrate(&dir, &mut store, std::slice::from_ref(&p)).is_err());
        assert!(fs::read(&path)? == *original && store.values.is_empty());
        p.host.pop();
        store.fail_read = true;
        assert!(migrate(&dir, &mut store, std::slice::from_ref(&p)).is_err());
        assert!(fs::read(&path)? == *original && store.values.is_empty());
        store.fail_read = false;
        let blocked = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&blocked, b"busy")?;
        assert!(migrate(&dir, &mut store, std::slice::from_ref(&p)).is_err());
        assert!(fs::read(&path)? == *original && store.values.is_empty());
        fs::remove_file(blocked)?;
        migrate(&dir, &mut store, std::slice::from_ref(&p))?;
        let reference = fs::read(&path)?;
        assert!(
            reference.starts_with(PREFIX)
                && !reference.windows(32).any(|w| w == original.as_slice())
        );
        assert_eq!(store.values.len(), 1);
        let cipher = load(&dir, false, &mut store)?;
        assert!(secret.open_with(&p, cipher)? == p.password);
        store.values.clear();
        assert!(load(&dir, true, &mut store).is_err());
        assert!(store.values.is_empty() && fs::read(&path)? == reference);
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
