use std::fs::{self, DirEntry, Metadata};
#[cfg(feature = "development")]
use std::fs::{File, OpenOptions};
use std::io;
use std::path::PathBuf;

pub(crate) struct CreateDir(pub ());

impl TryFrom<PathBuf> for CreateDir {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::create_dir(path)?;
        Ok(Self(()))
    }
}

pub(crate) struct CreateDirAll(pub ());

impl TryFrom<PathBuf> for CreateDirAll {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(path)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
pub(crate) struct RemoveDirAll(pub ());

#[cfg(feature = "development")]
impl TryFrom<PathBuf> for RemoveDirAll {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::remove_dir_all(path)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
pub(crate) struct Rename(pub ());

#[cfg(feature = "development")]
impl TryFrom<(PathBuf, PathBuf)> for Rename {
    type Error = io::Error;

    fn try_from((from, to): (PathBuf, PathBuf)) -> io::Result<Self> {
        fs::rename(from, to)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
pub(crate) struct CopyFile(pub ());

#[cfg(feature = "development")]
impl TryFrom<(PathBuf, PathBuf)> for CopyFile {
    type Error = io::Error;

    fn try_from((from, to): (PathBuf, PathBuf)) -> io::Result<Self> {
        fs::copy(from, to)?;
        Ok(Self(()))
    }
}

pub(crate) struct ReadDir(pub Vec<io::Result<DirEntry>>);

impl TryFrom<PathBuf> for ReadDir {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        Ok(Self(fs::read_dir(path)?.collect()))
    }
}

#[cfg(feature = "development")]
pub(crate) struct ReadMetadata(pub Metadata);

#[cfg(feature = "development")]
impl TryFrom<PathBuf> for ReadMetadata {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::metadata(path).map(Self)
    }
}

pub(crate) struct ReadSymlinkMetadata(pub Metadata);

impl TryFrom<PathBuf> for ReadSymlinkMetadata {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::symlink_metadata(path).map(Self)
    }
}

pub(crate) struct ReadLink(pub PathBuf);

impl TryFrom<PathBuf> for ReadLink {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        fs::read_link(path).map(Self)
    }
}

pub(crate) struct HardLink(pub ());

impl TryFrom<(PathBuf, PathBuf)> for HardLink {
    type Error = io::Error;

    fn try_from((original, link): (PathBuf, PathBuf)) -> io::Result<Self> {
        fs::hard_link(original, link)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
pub(crate) struct OpenRead(pub File);

#[cfg(feature = "development")]
impl TryFrom<PathBuf> for OpenRead {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path).map(Self)
    }
}

#[cfg(feature = "development")]
pub(crate) struct OpenAppend(pub File);

#[cfg(feature = "development")]
impl TryFrom<PathBuf> for OpenAppend {
    type Error = io::Error;

    fn try_from(path: PathBuf) -> io::Result<Self> {
        OpenOptions::new().append(true).open(path).map(Self)
    }
}
