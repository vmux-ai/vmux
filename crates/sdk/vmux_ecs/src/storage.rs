use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::NofollowNonblockFlags;

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::symlink_metadata(&target.0)
    }

    pub(crate) fn open_nofollow_nonblock(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblockFlags::from(&mut options);
        options.open(&target.0)
    }
}
