fn main() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";
    let ui_feature = std::env::var_os("CARGO_FEATURE_UI").is_some();

    if phone || os == "macos" || ui_feature {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone && os != "unknown" {
        println!("cargo::rustc-cfg=host");
    }
}
