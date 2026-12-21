fn main() {
    println!("cargo::rustc-check-cfg=cfg(host)");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os != "ios" {
        println!("cargo::rustc-cfg=host");
    }
}
