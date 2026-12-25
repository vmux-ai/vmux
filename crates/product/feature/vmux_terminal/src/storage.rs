use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn open_append(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        OpenOptions::new().create(true).append(true).open(&target.0)
    }
}
