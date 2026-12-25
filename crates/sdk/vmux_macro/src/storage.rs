use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn open_read(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        OpenOptions::new().read(true).open(&target.0)
    }
}
