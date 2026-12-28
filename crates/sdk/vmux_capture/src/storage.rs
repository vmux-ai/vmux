use std::fs::{self, Metadata};
use std::io;
use std::path::Path;

pub(crate) struct DirectoryTreeCreated;

impl TryFrom<&Path> for DirectoryTreeCreated {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::create_dir_all(path)?;
        Ok(Self)
    }
}

pub(crate) struct DirectoryCreated;

impl TryFrom<&Path> for DirectoryCreated {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::create_dir(path)?;
        Ok(Self)
    }
}

pub(crate) struct FileRemoved;

impl TryFrom<&Path> for FileRemoved {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::remove_file(path)?;
        Ok(Self)
    }
}

pub(crate) struct DirectoryRemoved;

impl TryFrom<&Path> for DirectoryRemoved {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::remove_dir(path)?;
        Ok(Self)
    }
}

pub(crate) struct FileMetadata(pub(crate) Metadata);

impl TryFrom<&Path> for FileMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(Self)
    }
}
