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
    nonce: [u8; 12],
    ciphertext: Vec<u8>,
}

fn random(bytes: &mut [u8]) -> Result<()> {
    SystemRandom::new()
        .fill(bytes)
        .map_err(|_| anyhow!("无法生成随机数"))
}

fn key(dir: &Path, create: bool) -> Result<LessSafeKey> {
    let path = dir.join(KEY_FILE);
    let mut material = Zeroizing::new([0u8; 32]);
    if create && !path.try_exists()? {
        random(&mut material[..])?;
        let mut out = crate::config::new_file(&path)?;
        #[cfg(target_os = "windows")]
        if let Err(error) = crate::windows::verify(&out) {
            drop(out);
            fs::remove_file(&path)?;
            return Err(error);
        }
        if let Err(e) = out.write_all(&material[..]).and_then(|_| out.sync_all()) {
            let _ = fs::remove_file(&path);
            return Err(e.into());
        }
    } else {
        #[cfg(target_os = "windows")]
        let mut input = {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_OPEN_REPARSE_POINT prevents following a substituted key.
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(0x00200000)
                .open(path)?;
            crate::windows::verify(&file)?;
            file
        };
        #[cfg(target_os = "macos")]
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        #[cfg(target_os = "macos")]
        let mut input = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = input.metadata()?;
        ensure!(
            meta.is_file() && meta.len() == 32,
            "本地密钥格式或文件权限异常"
        );
        #[cfg(target_os = "macos")]
        ensure!(meta.permissions().mode() & 0o077 == 0, "本地密钥权限异常");
        input.read_exact(&mut material[..])?;
    }
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::AES_256_GCM, &material[..]).map_err(|_| anyhow!("本地密钥无效"))?,
    ))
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
    pub fn seal(p: &Profile, dir: &Path) -> Result<Self> {
        let mut nonce = [0; 12];
        random(&mut nonce)?;
        let cipher = key(dir, true)?;
        let mut ciphertext = p.password.as_bytes().to_vec();
        cipher
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                binding(p)?,
                &mut ciphertext,
            )
            .map_err(|_| anyhow!("密码加密失败"))?;
        Ok(Self { nonce, ciphertext })
    }
    pub fn open(&self, p: &Profile, dir: &Path) -> Result<String> {
        let mut bytes = Zeroizing::new(self.ciphertext.clone());
        let plain = key(dir, false)?
            .open_in_place(
                Nonce::assume_unique_for_key(self.nonce),
                binding(p)?,
                &mut bytes,
            )
            .map_err(|_| anyhow!("本地密码校验失败"))?;
        Ok(std::str::from_utf8(plain)?.to_owned())
    }
}
