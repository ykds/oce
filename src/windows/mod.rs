use anyhow::{Result, ensure};
use std::{
    ffi::c_void,
    fs::File,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
};

unsafe extern "C" {
    fn oce_private_dir(path: *const u16) -> bool;
    fn oce_verify(file: *mut c_void) -> bool;
    fn oce_alert(message: *const u16);
    fn oce_sid(dest: *mut u16, capacity: usize) -> bool;
    fn oce_attributes() -> *mut c_void;
    fn oce_release(attrs: *mut c_void);
    fn oce_server_is_user(pipe: *mut c_void) -> bool;
}

pub fn alert(message: &str) {
    let wide: Vec<_> = message.encode_utf16().chain([0]).collect();
    unsafe { oce_alert(wide.as_ptr()) }
}

pub fn private_dir(dir: &Path) -> Result<()> {
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let wide: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    ensure!(
        unsafe { oce_private_dir(wide.as_ptr()) },
        "无法创建或验证仅当前用户可访问的目录 {}",
        dir.display()
    );
    Ok(())
}
pub fn verify(file: &File) -> Result<()> {
    ensure!(
        unsafe { oce_verify(file.as_raw_handle()) },
        "本地文件权限异常"
    );
    Ok(())
}

pub fn pipe_name() -> Result<String> {
    let mut sid = [0u16; 192];
    ensure!(
        unsafe { oce_sid(sid.as_mut_ptr(), sid.len()) },
        "无法确认用户身份"
    );
    let end = sid.iter().position(|v| *v == 0).unwrap();
    let scope = if cfg!(any(test, feature = "mirror")) {
        "test"
    } else {
        "desktop"
    };
    Ok(format!(
        r"\\.\pipe\OCE-{scope}-{}",
        String::from_utf16(&sid[..end])?
    ))
}

pub fn server(name: &str, first: bool) -> Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let attrs = unsafe { oce_attributes() };
    ensure!(!attrs.is_null(), "无法限制 MCP 管道访问权限");
    // CreateNamedPipe copies the descriptor before returning.
    let result = unsafe {
        ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, attrs)
    };
    unsafe { oce_release(attrs) };
    Ok(result?)
}

pub fn verify_server(pipe: &impl AsRawHandle) -> Result<()> {
    ensure!(
        unsafe { oce_server_is_user(pipe.as_raw_handle()) },
        "MCP 服务用户不匹配"
    );
    Ok(())
}

#[test]
fn private_directory_and_file() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oce 私有目录 {}", std::process::id()));
    private_dir(&root)?;
    let path = root.join("password.key");
    verify(&crate::config::new_file(&path)?)?;
    std::fs::remove_file(path)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn rejects_additional_readers() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oce-acl-{}", std::process::id()));
    private_dir(&dir)?;
    let file = dir.join("empty");
    std::fs::File::create_new(&file)?;
    // Broaden only the empty fixture. SIDs are independent of the OS language.
    let status = std::process::Command::new("icacls.exe")
        .arg(&file)
        .args(["/grant", "*S-1-1-0:R"])
        .status()?;
    assert!(status.success());
    assert!(verify(&File::open(&file)?).is_err());
    std::fs::remove_file(file)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

// Downloads can be redirected to another drive or a localized folder.
pub fn downloads() -> Option<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath},
    };
    let mut path = ptr::null_mut();
    unsafe {
        let status = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, ptr::null_mut(), &mut path);
        if path.is_null() {
            return None;
        }
        let result = (status >= 0).then(|| {
            let mut len = 0;
            while *path.add(len) != 0 {
                len += 1;
            }
            OsString::from_wide(std::slice::from_raw_parts(path, len)).into()
        });
        CoTaskMemFree(path.cast());
        result
    }
}

// Exports live outside the protected OCE directory. Set the ACL at creation.
pub fn create_export(path: &Path) -> Result<File> {
    use std::{os::windows::io::FromRawHandle, ptr};
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL},
    };
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    ensure!(!wide.contains(&0), "导出路径含空字符");
    wide.push(0);
    let attrs = unsafe { oce_attributes() };
    ensure!(!attrs.is_null(), "无法限制导出文件访问权限");
    let result = unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            attrs.cast(),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        let result = if handle == INVALID_HANDLE_VALUE {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(File::from_raw_handle(handle))
        };
        oce_release(attrs);
        result
    };
    let file = result?;
    verify(&file)?;
    Ok(file)
}
