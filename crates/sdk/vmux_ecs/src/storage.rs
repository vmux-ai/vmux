use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::path::Path;

use crate::platform::NofollowNonblockFlags;

pub(crate) struct DirectoryEntries(pub(crate) ReadDir);

impl TryFrom<&Path> for DirectoryEntries {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::read_dir(path).map(Self)
    }
}

pub(crate) struct SymlinkMetadata(pub(crate) Metadata);

impl TryFrom<&Path> for SymlinkMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(Self)
    }
}

pub(crate) struct NofollowNonblockFile(pub(crate) File);

impl TryFrom<&Path> for NofollowNonblockFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblockFlags::from(&mut options);
        options.open(path).map(Self)
    }
}
