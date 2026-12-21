use std::path::{Path, PathBuf};

use super::SafeStorageError;
use crate::platform::{Platform, ProfilePlatform};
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
        Platform::write_protected(&self.root, &self.path, bytes).map_err(|error| {
            SafeStorageError::Io(format!("failed to write {}: {error}", self.path.display()))
        })
    }

    pub(crate) fn remove(&self) -> Result<(), SafeStorageError> {
        ProfileFs::remove_optional(&self.path).map_err(|error| {
            SafeStorageError::Io(format!("failed to remove {}: {error}", self.path.display()))
        })
    }
}

impl From<std::io::Error> for SafeStorageError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
