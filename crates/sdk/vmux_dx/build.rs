use std::env;
#[cfg(feature = "development")]
use std::path::PathBuf;

#[path = "src/source.rs"]
#[cfg(feature = "development")]
mod source;

#[cfg(feature = "development")]
mod fs_jobs {
    use std::fs::{self, DirEntry, Metadata};
    use std::io;
    use std::path::PathBuf;

    pub(crate) struct ReadDir(pub Vec<io::Result<DirEntry>>);

    impl TryFrom<PathBuf> for ReadDir {
        type Error = io::Error;

        fn try_from(path: PathBuf) -> io::Result<Self> {
            Ok(Self(fs::read_dir(path)?.collect()))
        }
    }

    pub(crate) struct ReadSymlinkMetadata(pub Metadata);

    impl TryFrom<PathBuf> for ReadSymlinkMetadata {
        type Error = io::Error;

        fn try_from(path: PathBuf) -> io::Result<Self> {
            fs::symlink_metadata(path).map(Self)
        }
    }
}

#[cfg(feature = "development")]
mod platform {
    use std::fs::{File, Metadata, OpenOptions};
    use std::io;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    pub(crate) struct OpenedReadNofollowNonblockWithMetadata(pub(crate) (File, Metadata));

    impl TryFrom<&Path> for OpenedReadNofollowNonblockWithMetadata {
        type Error = io::Error;

        fn try_from(path: &Path) -> io::Result<Self> {
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK | libc::O_NOFOLLOW);
            let file = options.open(path)?;
            let metadata = file.metadata()?;
            Ok(Self((file, metadata)))
        }
    }
}

fn main() {
    println!(
        "cargo:rustc-env=VMUX_DX_HOST_TARGET={}",
        env::var("TARGET").unwrap()
    );
    #[cfg(feature = "package")]
    println!("cargo:rerun-if-env-changed=VMUX_UPDATE_PUBLIC_KEY");
    #[cfg(feature = "development")]
    development();
}

#[cfg(feature = "development")]
fn development() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let Some(root) = manifest_dir.ancestors().nth(3) else {
        println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY=external");
        return;
    };
    if !root.join("vmux.toml").is_file() || !root.join("Cargo.lock").is_file() {
        println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY=external");
        return;
    }
    let key = source::Source::try_from((root, || false))
        .expect("DX compiler inputs")
        .0;
    println!("cargo:rustc-env=VMUX_DX_SOURCE_KEY={key}");
    println!(
        "cargo:rerun-if-changed={}",
        root.join("vmux.toml").display()
    );
    for path in source::SourcePaths::try_from((root, &|| false))
        .expect("DX compiler paths")
        .0
    {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    for dir in source::BootstrapDirs::from(root).0 {
        println!(
            "cargo:rerun-if-changed={}",
            root.join(dir).join("src").display()
        );
    }
}
