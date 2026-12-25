use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0)
    }

    pub(crate) fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir(&target.0)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_file(&target.0)
    }

    pub(crate) fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_dir(&target.0)
    }

    pub(crate) fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::metadata(&target.0)
    }
}
