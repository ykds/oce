// The system panel only picks a path. File creation stays in the export code.
use eframe::egui::Context;
use std::sync::mpsc;

pub(super) type Pending = mpsc::Receiver<Option<String>>;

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
