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
