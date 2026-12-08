use std::fs::OpenOptions;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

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
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "protected file must be a regular file",
            ));
        }
        if metadata.len() > Self::MAX_PROTECTED_READ_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "protected file exceeds size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "protected file must be a regular file",
            ));
        }
        if opened.len() > Self::MAX_PROTECTED_READ_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "protected file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_PROTECTED_READ_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_PROTECTED_READ_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "protected file exceeds size limit",
            ));
        }
        Ok(Some(bytes))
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
        let sequence = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mcp-credentials");
        let temporary = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
        let result = Self::write_temporary(&temporary, bytes)
            .and_then(|_| std::fs::rename(&temporary, path))
            .and_then(|_| Self::sync_directory(parent));
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|error| error.to_string())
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
        let sequence = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("safe-storage");
        let temporary = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
        let result = Self::write_temporary(&temporary, bytes)
            .and_then(|_| std::fs::rename(&temporary, path))
            .and_then(|_| Self::sync_directory(parent));
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }

    fn write_temporary(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        #[cfg(unix)]
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    #[cfg(unix)]
    fn restrict_directory(path: &Path) -> std::io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }

    #[cfg(unix)]
    fn sync_directory(parent: &Path) -> std::io::Result<()> {
        std::fs::File::open(parent)?.sync_all()
    }

    #[cfg(not(unix))]
    fn sync_directory(_parent: &Path) -> std::io::Result<()> {
        Ok(())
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
