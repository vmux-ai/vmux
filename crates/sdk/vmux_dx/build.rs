#[path = "src/source.rs"]
#[cfg(feature = "development")]
mod source;

#[cfg(feature = "development")]
mod platform {
    use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
    use std::io;
    use std::path::Path;

    pub(crate) trait PlatformFs {
        fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
            fs::read_dir(path)
        }

        fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
            fs::symlink_metadata(path)
        }

        fn open_read_nofollow_nonblock(path: impl AsRef<Path>) -> io::Result<File> {
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::custom_flags(
                &mut options,
                libc::O_NONBLOCK | libc::O_NOFOLLOW,
            );
            options.open(path)
        }

        fn file_metadata(file: &File) -> io::Result<Metadata> {
            file.metadata()
        }
    }

    pub(crate) struct Host;

    impl PlatformFs for Host {}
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
