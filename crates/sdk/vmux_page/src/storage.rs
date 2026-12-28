use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(native_webview)]
use crate::platform::RegularReadFlags;

pub(crate) struct LinkMetadata(pub(crate) Metadata);

impl TryFrom<&Path> for LinkMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(Self)
    }
}

pub(crate) struct RegularReadFile(pub(crate) File);

impl TryFrom<&Path> for RegularReadFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(native_webview)]
        let _ = RegularReadFlags::from(&mut options);
        options.open(path).map(Self)
    }
}
