fn main() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";
    let has_ui_dep = std::env::var_os("CARGO_FEATURE_DESKTOP").is_some()
        || std::env::var_os("CARGO_FEATURE_TUI").is_some();

    if has_ui_dep && (phone || os == "macos") {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone {
        println!("cargo::rustc-cfg=host");
    }
}
