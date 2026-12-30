fn main() {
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
