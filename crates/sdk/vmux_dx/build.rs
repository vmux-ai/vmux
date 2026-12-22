#[path = "src/source.rs"]
#[cfg(feature = "development")]
mod source;

#[cfg(feature = "development")]
mod fs_jobs {
    use std::fs::{self, DirEntry, Metadata};
    use std::io;
    use std::path::PathBuf;

    pub(crate) trait Job {
        type Output;

        fn run(self) -> Self::Output;
    }

    pub(crate) struct ReadDir(pub PathBuf);

    impl Job for ReadDir {
        type Output = io::Result<Vec<io::Result<DirEntry>>>;

        fn run(self) -> Self::Output {
            Ok(fs::read_dir(self.0)?.collect())
        }
    }

    pub(crate) struct ReadSymlinkMetadata(pub PathBuf);

    impl Job for ReadSymlinkMetadata {
        type Output = io::Result<Metadata>;

        fn run(self) -> Self::Output {
            fs::symlink_metadata(self.0)
        }
    }
}

#[cfg(feature = "development")]
mod platform {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io;
    use std::path::Path;

    pub(crate) trait DxPlatform {
        fn open_read_nofollow_nonblock_with_metadata(
            path: impl AsRef<Path>,
        ) -> io::Result<(File, Metadata)> {
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::custom_flags(
                &mut options,
                libc::O_NONBLOCK | libc::O_NOFOLLOW,
            );
            let file = options.open(path)?;
            let metadata = file.metadata()?;
            Ok((file, metadata))
        }
    }

    pub(crate) struct Host;

    impl DxPlatform for Host {}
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
