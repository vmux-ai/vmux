use std::fs;
#[cfg(feature = "app")]
use std::fs::{Metadata, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0)
    }

    #[cfg(feature = "app")]
    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    #[cfg(feature = "app")]
    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::symlink_metadata(&target.0)
    }

    #[cfg(feature = "preferences")]
    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let source = Self(from.as_ref().to_path_buf());
        fs::rename(&source.0, to)
    }
}
