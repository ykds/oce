// The system panel only picks a path. File creation stays in the export code.
use eframe::egui::Context;
use std::sync::mpsc;

pub(super) type Pending = mpsc::Receiver<Option<String>>;

#[cfg(target_os = "macos")]
pub(super) fn choose(
    ctx: &Context,
    directory: &str,
    filename: &str,
    json: bool,
) -> anyhow::Result<Pending> {
    use std::ffi::{CStr, CString, c_char, c_void};

    unsafe extern "C" {
        fn oce_choose_export(
            directory: *const c_char,
            filename: *const c_char,
            json: bool,
            state: *mut c_void,
            done: extern "C" fn(*mut c_void, *const c_char),
        );
    }

    type Reply = (Context, mpsc::Sender<Option<String>>);
    extern "C" fn finish(state: *mut c_void, path: *const c_char) {
        // AppKit calls once, including on cancellation. The tab may already be closed.
        let (ctx, tx) = *unsafe { Box::from_raw(state.cast::<Reply>()) };
        if path.is_null() {
            let _ = tx.send(None);
        } else if let Ok(path) = unsafe { CStr::from_ptr(path) }.to_str() {
            let _ = tx.send(Some(path.to_owned()));
        }
        ctx.request_repaint();
    }

    let directory = CString::new(directory)?;
    let filename = CString::new(filename)?;
    let (tx, rx) = mpsc::channel();
    let reply: Box<Reply> = Box::new((ctx.clone(), tx));
    unsafe {
        oce_choose_export(
            directory.as_ptr(),
            filename.as_ptr(),
            json,
            Box::into_raw(reply).cast(),
            finish,
        );
    }
    Ok(rx)
}

#[cfg(target_os = "windows")]
pub(super) fn choose(
    ctx: &Context,
    directory: &str,
    filename: &str,
    json: bool,
) -> anyhow::Result<Pending> {
    use windows_sys::{
        Win32::{Foundation::HWND, UI::Controls::Dialogs::*},
        core::w,
    };

    unsafe extern "C" {
        fn oce_main_window() -> HWND;
    }

    anyhow::ensure!(
        !directory.contains('\0') && !filename.contains('\0'),
        "路径含空字符"
    );
    let directory: Vec<_> = directory.encode_utf16().chain([0]).collect();
    let mut file: Vec<_> = filename.encode_utf16().collect();
    anyhow::ensure!(file.len() < 32768, "文件名过长");
    file.resize(32768, 0);

    // Resolve the owner on the UI thread, but keep the modal loop out of egui.
    let owner = unsafe { oce_main_window() } as isize;
    anyhow::ensure!(owner != 0, "未找到主窗口");
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::Builder::new().spawn(move || {
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner as HWND,
            lpstrTitle: w!("选择保存位置"),
            lpstrInitialDir: directory.as_ptr(),
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            lpstrFilter: if json {
                w!("JSON (*.json)\0*.json\0")
            } else {
                w!("CSV (*.csv)\0*.csv\0")
            },
            nFilterIndex: 1,
            lpstrDefExt: if json { w!("json") } else { w!("csv") },
            Flags: OFN_EXPLORER
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_HIDEREADONLY
                | OFN_NOTESTFILECREATE,
            ..Default::default()
        };
        let selected = if unsafe { GetSaveFileNameW(&mut dialog) } != 0 {
            let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
            Some(String::from_utf16(&file[..end]).unwrap_or_default())
        } else if unsafe { CommDlgExtendedError() } == 0 {
            None
        } else {
            Some(String::new())
        };
        let _ = tx.send(selected);
        ctx.request_repaint();
    })?;
    Ok(rx)
}
