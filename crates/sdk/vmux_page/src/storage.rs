use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(native_webview)]
use crate::platform::{Host, PagePlatform};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::symlink_metadata(&target.0)
    }

    pub(crate) fn open_regular_read(path: impl AsRef<Path>) -> io::Result<File> {
        let target = Self(path.as_ref().to_path_buf());
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(native_webview)]
        Host::apply_regular_read_flags(&mut options);
        options.open(&target.0)
    }
}
