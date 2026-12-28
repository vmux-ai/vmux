use std::io;
use std::path::{Path, PathBuf};

use super::SafeStorageError;
use crate::platform::ProtectedFileWritten;
use crate::storage::fs::ProfileFs;

pub struct ProtectedFile {
    root: PathBuf,
    path: PathBuf,
}

impl ProtectedFile {
    pub(crate) fn new(root: PathBuf, path: PathBuf) -> Self {
        Self { root, path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self) -> Result<Option<Vec<u8>>, SafeStorageError> {
        ProfileFs::read_optional(&self.path).map_err(|error| {
            SafeStorageError::Io(format!("failed to read {}: {error}", self.path.display()))
        })
    }

    pub fn write(&self, bytes: &[u8]) -> Result<(), SafeStorageError> {
        ProtectedFileWritten::try_from((self.root.as_path(), self.path.as_path(), bytes))
            .map(|_| ())
            .map_err(|error| {
                SafeStorageError::Io(format!("failed to write {}: {error}", self.path.display()))
            })
    }

    pub fn remove(&self) -> Result<(), SafeStorageError> {
        ProfileFs::remove_optional(&self.path).map_err(|error| {
            SafeStorageError::Io(format!("failed to remove {}: {error}", self.path.display()))
        })
    }
}

impl From<io::Error> for SafeStorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
