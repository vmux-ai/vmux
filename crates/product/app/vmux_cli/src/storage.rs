use std::fs::{self, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }
}
