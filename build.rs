fn main() {
    match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => macos(),
        "windows" => {
            let mut build = cc::Build::new();
            windows_icon(&build);
            for source in ["src/windows/menu.c", "src/windows/security.c"] {
                println!("cargo:rerun-if-changed={source}");
                build.file(source);
            }
            if std::env::var_os("CARGO_FEATURE_MIRROR").is_some() {
                build.define("OCE_MIRROR", None);
            }
            build
                .flag_if_supported("/utf-8")
                .flag_if_supported("/std:c11")
                .compile("oce_windows");
            for lib in [
                "user32", "shell32", "advapi32", "gdi32", "dwmapi", "shcore", "psapi",
            ] {
                println!("cargo:rustc-link-lib={lib}");
            }
        }
        other => panic!("Unsupported OCE target: {other}"),
    }
}

fn macos() {
    println!("cargo:rerun-if-changed=src/menu.m");
    let mut build = cc::Build::new();
    if std::env::var_os("CARGO_FEATURE_MIRROR").is_some() {
        build.define("OCE_MIRROR", None);
    }
    build
        .file("src/menu.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .compile("oce_menu");
    println!("cargo:rustc-link-lib=framework=Carbon");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,UniformTypeIdentifiers");
}

// The Windows resource compiler reads a PNG-backed ICO. Use the same bundled
// artwork as eframe and the tray without depending on a separate icon editor.
fn windows_icon(build: &cc::Build) {
    use std::{env, fs, path::PathBuf, process::Command};
    println!("cargo:rerun-if-changed=assets/oce.png");
    let png = fs::read("assets/oce.png").unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut ico = vec![0, 0, 1, 0, 1, 0, png[19], png[23], 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    fs::write(out.join("oce.ico"), ico).unwrap();
    fs::write(out.join("oce.rc"), "1 ICON \"oce.ico\"\r\n").unwrap();
    let compiler = build.get_compiler().to_command();
    let rc = compiler
        .get_envs()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .and_then(|(_, path)| path)
        .and_then(|path| {
            env::split_paths(path)
                .map(|p| p.join("rc.exe"))
                .find(|p| p.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "/fo", "oce.res", "oce.rc"])
        .status()
        .expect("Windows SDK rc.exe is required");
    assert!(status.success(), "OCE icon compilation failed");
    println!("cargo:rustc-link-arg={}", out.join("oce.res").display());
}
