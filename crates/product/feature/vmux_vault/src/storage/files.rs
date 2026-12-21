use std::fs::Metadata;
use std::path::Path;

use crate::platform::{Platform, VaultPlatform};

pub(crate) struct FileAttributes;

impl FileAttributes {
    pub(crate) fn mode(metadata: &Metadata) -> u32 {
        Platform::file_mode(metadata)
    }

    pub(crate) fn symlink_target(path: &Path) -> Result<Vec<u8>, String> {
        Platform::symlink_target(path)
    }

    pub(crate) fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String> {
        Platform::create_symlink(path, target)
    }
}
