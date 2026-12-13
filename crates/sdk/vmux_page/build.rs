fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");
    println!("cargo::rustc-check-cfg=cfg(native_webview)");
    println!("cargo::rustc-check-cfg=cfg(native_host)");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";
    let webview_feature = std::env::var_os("CARGO_FEATURE_WEBVIEW").is_some();
    let native_feature = std::env::var_os("CARGO_FEATURE_NATIVE").is_some();

    if phone || os == "macos" {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone {
        println!("cargo::rustc-cfg=host");
    }
    if webview_feature && matches!(os.as_str(), "ios" | "macos" | "linux" | "windows") {
        println!("cargo::rustc-cfg=native_webview");
    }
    if native_feature && matches!(os.as_str(), "macos" | "linux" | "windows") {
        println!("cargo::rustc-cfg=native_host");
    }
}
