use std::path::{Path, PathBuf};

use vmux_path::BoundedFile;

use crate::ProjectsDirectoryError;
use crate::platform::BrowserProfileLinkCreated;

pub(crate) struct ProfileFs(PathBuf);

impl ProfileFs {
    const MAX_PROTECTED_READ_BYTES: u64 = 1024 * 1024;

    pub(crate) fn ensure_projects_dir(path: PathBuf) -> Result<PathBuf, ProjectsDirectoryError> {
        let target = Self(path);
        std::fs::create_dir_all(&target.0).map_err(ProjectsDirectoryError::Create)?;
        target
            .0
            .canonicalize()
            .map_err(ProjectsDirectoryError::Resolve)
    }

    pub(crate) fn ensure_dir_all(path: &Path) {
        let target = Self(path.to_path_buf());
        let _ = std::fs::create_dir_all(&target.0);
    }

    pub(crate) fn prepare_browser_profile(destination: &Path) -> std::io::Result<()> {
        let target = Self(destination.to_path_buf());
        if let Ok(metadata) = target.0.symlink_metadata() {
            if metadata.file_type().is_symlink() && !target.0.exists() {
                std::fs::remove_file(&target.0)?;
            } else {
                return Ok(());
            }
        }
        let Some(parent) = target.0.parent() else {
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
            let _ = BrowserProfileLinkCreated::try_from((source.as_path(), target.0.as_path()))?;
        }
        Ok(())
    }

    pub(crate) fn read_optional(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        let target = Self(path.to_path_buf());
        BoundedFile::read_optional_regular(&target.0, Self::MAX_PROTECTED_READ_BYTES)
    }

    pub(crate) fn remove_optional(path: &Path) -> std::io::Result<()> {
        let target = Self(path.to_path_buf());
        match std::fs::remove_file(&target.0) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}
