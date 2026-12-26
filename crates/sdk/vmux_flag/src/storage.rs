use std::fs::{self, File, OpenOptions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_file(&target.0)
    }

    pub(crate) fn create_new_file(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target.0)
    }

    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let source = Self(from.as_ref().to_path_buf());
        fs::rename(&source.0, to)
    }
}
