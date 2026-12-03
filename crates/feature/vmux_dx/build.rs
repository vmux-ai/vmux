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
    let root = manifest_dir.ancestors().nth(3).unwrap();
    let key = source::Source::key(root, || false).expect("DX compiler inputs");
    println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY={key}");
    for path in source::Source::paths(root, &|| false).expect("DX compiler paths") {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    for (group, name) in [
        ("feature", "vmux_dx"),
        ("app", "vmux_cli"),
        ("sdk", "vmux_feature"),
        ("sdk", "vmux_ecs"),
        ("sdk", "vmux_api"),
        ("sdk", "vmux_channel"),
        ("sdk", "vmux_job"),
        ("sdk", "vmux_store"),
        ("sdk", "vmux_watch"),
        ("sdk", "vmux_task"),
        ("sdk", "vmux_time"),
        ("sdk", "vmux_macro"),
    ] {
        println!(
            "cargo:rerun-if-changed={}",
            root.join("crates")
                .join(group)
                .join(name)
                .join("src")
                .display()
        );
    }
}
