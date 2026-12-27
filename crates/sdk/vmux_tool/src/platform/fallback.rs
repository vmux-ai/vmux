use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::Path;

use super::{
    DeviceInode, DirectoryLocation, ExclusiveMove, ExclusiveRenameAt, LinkTargetAt,
    NofollowNonblockApplied, NonblockApplied, OpenedChildDirectory, OpenedDirectory, OpenedEntry,
    PrivateSubdirCreated, SameFile, SymlinkedAt, UnlinkedAt,
};

impl From<&mut OpenOptions> for NonblockApplied {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl TryFrom<&Metadata> for DeviceInode {
    type Error = String;

    fn try_from(_metadata: &Metadata) -> Result<Self, Self::Error> {
        Err("native file identity is unsupported on this platform".into())
    }
}

impl TryFrom<(&Path, &Path)> for ExclusiveMove {
    type Error = String;

    fn try_from((_source, _target): (&Path, &Path)) -> Result<Self, Self::Error> {
        Err("exclusive native moves are unsupported on this platform".into())
    }
}

impl TryFrom<&Path> for OpenedDirectory {
    type Error = io::Error;

    fn try_from(_path: &Path) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr, bool)> for OpenedChildDirectory {
    type Error = io::Error;

    fn try_from((_dir, _name, _scoped): (&File, &OsStr, bool)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr)> for OpenedEntry {
    type Error = io::Error;

    fn try_from((_dir, _name): (&File, &OsStr)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr)> for PrivateSubdirCreated {
    type Error = io::Error;

    fn try_from((_dir, _name): (&File, &OsStr)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr, &File, &OsStr)> for ExclusiveRenameAt {
    type Error = io::Error;

    fn try_from(
        (_dir, _name, _target, _destination): (&File, &OsStr, &File, &OsStr),
    ) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr, bool)> for UnlinkedAt {
    type Error = io::Error;

    fn try_from((_dir, _name, _directory): (&File, &OsStr, bool)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr)> for LinkTargetAt {
    type Error = io::Error;

    fn try_from((_dir, _name): (&File, &OsStr)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<&File> for DirectoryLocation {
    type Error = io::Error;

    fn try_from(_dir: &File) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &File)> for SameFile {
    type Error = io::Error;

    fn try_from((_left, _right): (&File, &File)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &Path, &OsStr)> for SymlinkedAt {
    type Error = io::Error;

    fn try_from((_dir, _source, _name): (&File, &Path, &OsStr)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}
