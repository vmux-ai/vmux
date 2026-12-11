#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use vmux_path::{AtomicFile, BoundedFile};

pub(crate) struct ProfileFsDriver;

impl ProfileFsDriver {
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
            #[cfg(unix)]
            std::os::unix::fs::symlink(source.file_name().unwrap(), destination)?;
            #[cfg(not(unix))]
            let _ = source;
        }
        Ok(())
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn directory_has_entries(path: &Path) -> bool {
        std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
    }

    const MAX_PROTECTED_READ_BYTES: u64 = 1024 * 1024;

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

    #[cfg(any(not(target_os = "macos"), test))]
    pub(crate) fn write_restricted(path: &Path, bytes: &[u8]) -> Result<(), String> {
        let Some(parent) = path.parent() else {
            return Err("MCP credential path has no parent".to_string());
        };
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        Self::restrict_directory(parent).map_err(|error| error.to_string())?;
        AtomicFile::write_private(path, bytes).map_err(|error| error.to_string())
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn write_protected(root: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let Some(parent) = path.parent() else {
            return Err(std::io::Error::other(
                "Vmux Safe Storage path has no parent",
            ));
        };
        std::fs::create_dir_all(parent)?;
        Self::restrict_directory(root)?;
        Self::restrict_directory(parent)?;
        AtomicFile::write_private(path, bytes)
    }

    #[cfg(unix)]
    fn restrict_directory(path: &Path) -> std::io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn write_restricted_replaces_credentials_atomically_with_private_mode() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mcp-credentials/account.json");

        ProfileFsDriver::write_restricted(&path, br#"{"token":"first"}"#).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"token":"first"}"#);

        #[cfg(unix)]
        let first_inode = {
            let meta = std::fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            meta.ino()
        };

        ProfileFsDriver::write_restricted(&path, br#"{"token":"second"}"#).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"token":"second"}"#);

        #[cfg(unix)]
        {
            let meta = std::fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            assert_ne!(meta.ino(), first_inode);
        }

        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
