use super::*;
use std::{io, ptr};
use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};
use zeroize::Zeroize;

pub(super) struct Vault;

fn target(id: &str) -> Vec<u16> {
    format!("local.oce.master.v1/{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

// CredReadW returns one allocation, including the secret. Wipe it before release.
struct Entry(*mut CREDENTIALW);
impl Drop for Entry {
    fn drop(&mut self) {
        unsafe {
            let entry = &*self.0;
            if !entry.CredentialBlob.is_null() {
                std::slice::from_raw_parts_mut(
                    entry.CredentialBlob,
                    entry.CredentialBlobSize as usize,
                )
                .zeroize();
            }
            CredFree(self.0.cast());
        }
    }
}
fn lookup(name: &[u16]) -> io::Result<Option<Entry>> {
    let mut entry = ptr::null_mut();
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut entry) } != 0 {
        return Ok(Some(Entry(entry)));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
        Ok(None)
    } else {
        Err(err)
    }
}

impl Store for Vault {
    fn add(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        let mut name = target(id);
        ensure!(
            bytes.len() == 32 && lookup(&name)?.is_none(),
            "主密钥长度错误或凭据已存在"
        );
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            CredentialBlob: bytes.as_ptr().cast_mut(),
            CredentialBlobSize: bytes.len() as u32,
            ..Default::default()
        };
        if unsafe { CredWriteW(&entry, 0) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }

    fn read(&mut self, id: &str) -> Result<Material> {
        let entry =
            lookup(&target(id))?.ok_or_else(|| anyhow!("Windows 凭据管理器中未找到主密钥"))?;
        let data = unsafe { &*entry.0 };
        ensure!(
            data.CredentialBlobSize == 32 && !data.CredentialBlob.is_null(),
            "凭据主密钥格式错误"
        );
        let mut key = Zeroizing::new([0; 32]);
        key.copy_from_slice(unsafe { std::slice::from_raw_parts(data.CredentialBlob, 32) });
        Ok(key)
    }

    fn remove(&mut self, id: &str) -> Result<()> {
        if unsafe { CredDeleteW(target(id).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
                return Err(err.into());
            }
        }
        Ok(())
    }
}
