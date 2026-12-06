#[path = "src/source.rs"]
#[cfg(feature = "development")]
mod source;
#[path = "src/driver"]
#[cfg(feature = "development")]
mod driver {
    pub(crate) mod source;
}

fn main() {
    println!(
        "cargo:rustc-env=VMUX_DX_HOST_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!("cargo:rerun-if-env-changed=VMUX_UPDATE_PUBLIC_KEY");
    #[cfg(feature = "development")]
    development();
}

#[cfg(feature = "development")]
fn development() {
    let manifest_dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"),
    );
    let Some(root) = manifest_dir.ancestors().nth(3) else {
        println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY=external");
        return;
    };
    if !root.join("vmux.toml").is_file() || !root.join("Cargo.lock").is_file() {
        println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY=external");
        return;
    }
    let key = source::Source::key(root, || false).expect("DX compiler inputs");
    println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY={key}");
    println!(
        "cargo:rerun-if-changed={}",
        root.join("vmux.toml").display()
    );
    for path in source::Source::paths(root, &|| false).expect("DX compiler paths") {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    for dir in source::Source::bootstrap_dirs(root) {
        println!(
            "cargo:rerun-if-changed={}",
            root.join(dir).join("src").display()
        );
    }
}
