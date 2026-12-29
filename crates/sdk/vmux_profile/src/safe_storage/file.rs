use std::io;
use std::path::{Path, PathBuf};

use super::SafeStorageError;
use crate::platform::ProtectedFileWritten;
use crate::storage::fs::{OptionalProtectedBytes, RemovedOptionalFile};

pub struct ProtectedFile {
    root: PathBuf,
    path: PathBuf,
}

impl From<(PathBuf, PathBuf)> for ProtectedFile {
    fn from((root, path): (PathBuf, PathBuf)) -> Self {
        Self { root, path }
    }
}

impl AsRef<Path> for ProtectedFile {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

pub(crate) struct ProtectedFileBytes(pub(crate) Option<Vec<u8>>);

impl TryFrom<&ProtectedFile> for ProtectedFileBytes {
    type Error = SafeStorageError;

    fn try_from(file: &ProtectedFile) -> Result<Self, Self::Error> {
        OptionalProtectedBytes::try_from(file.path.as_path())
            .map(|bytes| Self(bytes.0))
            .map_err(|error| {
                SafeStorageError::Io(format!("failed to read {}: {error}", file.path.display()))
            })
    }
}

pub(crate) struct ProtectedFileSaved(pub(crate) ());

impl TryFrom<(&ProtectedFile, &[u8])> for ProtectedFileSaved {
    type Error = SafeStorageError;

    fn try_from((file, bytes): (&ProtectedFile, &[u8])) -> Result<Self, Self::Error> {
        ProtectedFileWritten::try_from((file.root.as_path(), file.path.as_path(), bytes))
            .map(|_| Self(()))
            .map_err(|error| {
                SafeStorageError::Io(format!("failed to write {}: {error}", file.path.display()))
            })
    }
}

pub(crate) struct ProtectedFileRemoved(pub(crate) ());

impl TryFrom<&ProtectedFile> for ProtectedFileRemoved {
    type Error = SafeStorageError;

    fn try_from(file: &ProtectedFile) -> Result<Self, Self::Error> {
        RemovedOptionalFile::try_from(file.path.as_path())
            .map(|_| Self(()))
            .map_err(|error| {
                SafeStorageError::Io(format!("failed to remove {}: {error}", file.path.display()))
            })
    }
}

impl From<io::Error> for SafeStorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
