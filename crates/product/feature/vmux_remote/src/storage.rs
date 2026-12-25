use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let source = Self(from.as_ref().to_path_buf());
        fs::rename(&source.0, to)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_file(&target.0)
    }
}
