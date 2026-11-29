fn main() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");
    println!("cargo::rustc-check-cfg=cfg(bevy_linked)");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";

    if phone || os == "macos" {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone {
        println!("cargo::rustc-cfg=host");
    }
    if std::env::var_os("CARGO_FEATURE_BEVY").is_some() {
        println!("cargo::rustc-cfg=bevy_linked");
    }
}
