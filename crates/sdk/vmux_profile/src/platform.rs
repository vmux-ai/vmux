use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use vmux_path::AtomicFile;
use zeroize::Zeroizing;

use crate::ProfilePaths;
use crate::account_credentials::AccountCredentialsError;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorageContext, SafeStorageError};

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use other::Platform;
#[cfg(target_os = "windows")]
pub(crate) use windows::Platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod other;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) type McpCredentialBackend = <Platform as McpCredentialPlatform>::Backend;

pub(crate) trait ProfilePlatform {
    fn native_home() -> PathBuf;

    fn data_base(home: PathBuf) -> PathBuf;

    fn remote_app_data_base() -> Option<PathBuf>;

    fn apply_nofollow_nonblock(options: &mut OpenOptions);

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()>;

    fn restrict_directory(path: &Path) -> io::Result<()>;

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool>;

    fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()>;

    fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, AccountCredentialsError>;

    fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, AccountCredentialsError>;

    fn read_safe_storage_root(
        context: &SafeStorageContext,
        silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError>;

    fn write_safe_storage_root(
        context: &SafeStorageContext,
        payload: &[u8],
    ) -> Result<(), SafeStorageError>;

    fn safe_storage_root_exists_silently() -> bool;

    fn acquire_root_lock(directory: &Path) -> io::Result<File> {
        let lock_dir = directory.parent().unwrap_or(directory);
        std::fs::create_dir_all(lock_dir)?;
        let lock_path = lock_dir.join(".safe-storage-root.lock");
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        Self::apply_nofollow_nonblock(&mut options);
        let file = options.open(&lock_path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Vmux Safe Storage root lock is not a regular file",
            ));
        }
        loop {
            match file.lock() {
                Ok(()) => return Ok(file),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn directory_has_entries(path: &Path) -> bool {
        std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
    }

    #[cfg(any(
        not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
        test
    ))]
    fn write_restricted(path: &Path, bytes: &[u8]) -> Result<(), McpCredentialStorageError> {
        let Some(parent) = path.parent() else {
            return Err(McpCredentialStorageError::MissingParentPath);
        };
        std::fs::create_dir_all(parent)?;
        Self::restrict_directory(parent)?;
        AtomicFile::write_private(path, bytes).map_err(McpCredentialStorageError::from)
    }

    fn write_protected(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let Some(parent) = path.parent() else {
            return Err(io::Error::other("Vmux Safe Storage path has no parent"));
        };
        std::fs::create_dir_all(parent)?;
        Self::restrict_directory(root)?;
        Self::restrict_directory(parent)?;
        AtomicFile::write_private(path, bytes)
    }
}

pub(crate) trait McpCredentialPlatform {
    type Backend: Clone;

    fn create_backend(paths: &ProfilePaths) -> Self::Backend;

    fn load_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<Option<McpOauthCredentials>, McpCredentialStorageError>;

    fn store_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), McpCredentialStorageError>;

    fn remove_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), McpCredentialStorageError>;
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    use super::*;

    #[test]
    fn write_restricted_replaces_credentials_atomically_with_private_mode() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mcp-credentials/account.json");

        Platform::write_restricted(&path, br#"{"token":"first"}"#).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"token":"first"}"#);

        #[cfg(unix)]
        let first_inode = {
            let meta = std::fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            meta.ino()
        };

        Platform::write_restricted(&path, br#"{"token":"second"}"#).unwrap();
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
