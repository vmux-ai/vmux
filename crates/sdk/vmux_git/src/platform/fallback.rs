use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

#[cfg(feature = "ui")]
use super::GhExecutable;
use super::{
    ConfiguredCommand, ExclusiveLockAttempt, ExclusiveRename, FileDescriptorId, FileIdentity,
    GitExecutable, IndexPathSpec, MetadataIdentity, MetadataMarker, PlatformPath,
    PlatformPathBytes, PlatformQuery, RegularReadFlags, WorktreeFileLocked, WorktreeFileUnlocked,
};
use crate::core::repository::GitError;

impl From<&mut Command> for ConfiguredCommand {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}

impl From<PlatformQuery> for GitExecutable {
    fn from(_: PlatformQuery) -> Self {
        Self(OsString::from("git"))
    }
}

#[cfg(feature = "ui")]
impl From<PlatformQuery> for GhExecutable {
    fn from(_: PlatformQuery) -> Self {
        Self(OsString::from("gh"))
    }
}

impl From<&Metadata> for MetadataIdentity {
    fn from(_metadata: &Metadata) -> Self {
        Self((0, 0))
    }
}

impl From<&Metadata> for FileIdentity {
    fn from(_metadata: &Metadata) -> Self {
        Self(None)
    }
}

impl From<&Metadata> for MetadataMarker {
    fn from(metadata: &Metadata) -> Self {
        if metadata.is_file() {
            let (secs, nanos) = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or((0, 0), |duration| {
                    (
                        duration.as_secs() as i64,
                        i64::from(duration.subsec_nanos()),
                    )
                });
            return Self((0, 0, metadata.len(), secs, nanos));
        }
        Self((0, 0, 0, 0, 0))
    }
}

impl TryFrom<&File> for WorktreeFileLocked {
    type Error = GitError;

    fn try_from(_file: &File) -> Result<Self, Self::Error> {
        Ok(Self(()))
    }
}

impl From<&File> for WorktreeFileUnlocked {
    fn from(_file: &File) -> Self {
        Self(())
    }
}

impl TryFrom<&File> for ExclusiveLockAttempt {
    type Error = io::Error;

    fn try_from(_file: &File) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }
}

impl From<&File> for FileDescriptorId {
    fn from(_file: &File) -> Self {
        Self(None)
    }
}

impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl From<&Path> for PlatformPathBytes {
    fn from(path: &Path) -> Self {
        Self(path.to_string_lossy().as_bytes().to_vec())
    }
}

impl From<&[u8]> for PlatformPath {
    fn from(bytes: &[u8]) -> Self {
        Self(PathBuf::from(String::from_utf8_lossy(bytes).into_owned()))
    }
}

impl From<&Path> for IndexPathSpec {
    fn from(target: &Path) -> Self {
        Self(OsString::from(format!(":{}", target.to_string_lossy())))
    }
}

impl TryFrom<(&Path, &Path)> for ExclusiveRename {
    type Error = io::Error;

    fn try_from((_source, _destination): (&Path, &Path)) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic repository provisioning is unsupported on this platform",
        ))
    }
}
