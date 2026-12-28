use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

pub struct DirectoryTreeCreated;

impl TryFrom<&Path> for DirectoryTreeCreated {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::create_dir_all(path)?;
        Ok(Self)
    }
}

pub struct DirectoryEntries(pub ReadDir);

impl TryFrom<&Path> for DirectoryEntries {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::read_dir(path).map(Self)
    }
}

pub struct LinkMetadata(pub Metadata);

impl TryFrom<&Path> for LinkMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(Self)
    }
}

pub struct EntryMetadata(pub Metadata);

impl TryFrom<&Path> for EntryMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(Self)
    }
}

pub struct ReadOnlyFile(pub File);

impl TryFrom<&Path> for ReadOnlyFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path).map(Self)
    }
}

pub struct AppendFile(pub File);

impl TryFrom<&Path> for AppendFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(Self)
    }
}

pub struct CanonicalPath(pub PathBuf);

impl TryFrom<&Path> for CanonicalPath {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::canonicalize(path).map(Self)
    }
}

pub struct FileRemoved;

impl TryFrom<&Path> for FileRemoved {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::remove_file(path)?;
        Ok(Self)
    }
}

pub struct DirectoryTreeRemoved;

impl TryFrom<&Path> for DirectoryTreeRemoved {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::remove_dir_all(path)?;
        Ok(Self)
    }
}

pub struct EntryRenamed;

impl TryFrom<(&Path, &Path)> for EntryRenamed {
    type Error = io::Error;

    fn try_from((from, to): (&Path, &Path)) -> io::Result<Self> {
        fs::rename(from, to)?;
        Ok(Self)
    }
}

pub struct CreatedNewFile(pub File);

impl TryFrom<&Path> for CreatedNewFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(Self)
    }
}
