use std::path::{Path, PathBuf};

use vmux_path::BoundedFile;

use crate::platform::{Platform, ProfilePlatform};

pub(crate) struct ProfileFs;

impl ProfileFs {
    const MAX_PROTECTED_READ_BYTES: u64 = 1024 * 1024;

    pub(crate) fn ensure_projects_dir(path: PathBuf) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&path)
            .map_err(|error| format!("failed to create projects directory: {error}"))?;
        path.canonicalize()
            .map_err(|error| format!("failed to resolve projects directory: {error}"))
    }

    pub(crate) fn ensure_dir_all(path: &Path) {
        let _ = std::fs::create_dir_all(path);
    }

    pub(crate) fn prepare_browser_profile(destination: &Path) -> std::io::Result<()> {
        if let Ok(metadata) = destination.symlink_metadata() {
            if metadata.file_type().is_symlink() && !destination.exists() {
                std::fs::remove_file(destination)?;
            } else {
                return Ok(());
            }
        }
        let Some(parent) = destination.parent() else {
            return Ok(());
        };
        if !parent.exists() {
            return Ok(());
        }
        let mut source = None;
        let mut newest = std::time::SystemTime::UNIX_EPOCH;
        for entry in std::fs::read_dir(parent)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir()
                || !entry.file_name().to_string_lossy().starts_with("local-")
            {
                continue;
            }
            let modified = entry.metadata()?.modified()?;
            if source.is_none() || modified > newest {
                newest = modified;
                source = Some(entry.path());
            }
        }
        if let Some(source) = source {
            Platform::create_browser_profile_link(&source, destination)?;
        }
        Ok(())
    }

    pub(crate) fn read_optional(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        BoundedFile::read_optional_regular(path, Self::MAX_PROTECTED_READ_BYTES)
    }

    pub(crate) fn remove_optional(path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}
