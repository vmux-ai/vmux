use std::env;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(bevy_linked)");

    if env::var_os("CARGO_FEATURE_BEVY").is_some() {
        println!("cargo::rustc-cfg=bevy_linked");
    }
}
