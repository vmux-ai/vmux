use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use vmux_path::{AtomicFile, FileLock, SecurePath};
use zeroize::Zeroizing;

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use crate::ProfilePaths;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use crate::safe_storage::{SafeStorage, SafeStorageContext, SafeStorageName};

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

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) type McpCredentialBackend = SafeStorageContext;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) type McpCredentialBackend = ();

pub(crate) struct NativeHome(pub(crate) PathBuf);

pub(crate) struct DataBase(pub(crate) PathBuf);

#[derive(Clone, Copy)]
pub(crate) struct CurrentRemoteApp;

#[cfg(feature = "logging")]
pub(crate) struct NofollowNonblockApplied(pub(crate) ());

pub(crate) struct BrowserProfileLinkCreated(pub(crate) ());

pub(crate) struct LockDowngradedToShared(pub(crate) bool);

pub(crate) struct RelocatedNoReplace(pub(crate) ());

pub(crate) struct ExistingAccountEnvelope(pub(crate) Option<Vec<u8>>);

pub(crate) struct AccountLock(pub(crate) File);

pub(crate) struct SafeStorageRootData(pub(crate) Option<Zeroizing<Vec<u8>>>);

pub(crate) struct SafeStorageRootWritten(pub(crate) ());

pub(crate) struct SafeStorageRootExistsSilently(pub(crate) bool);

pub(crate) struct RootLock(pub(crate) File);

impl TryFrom<&Path> for RootLock {
    type Error = io::Error;

    fn try_from(directory: &Path) -> io::Result<Self> {
        let lock_dir = directory.parent().unwrap_or(directory);
        let lock_path = lock_dir.join(".safe-storage-root.lock");
        let file = FileLock::open_regular(&lock_path)?;
        FileLock::lock_exclusive(&file)?;
        Ok(Self(file))
    }
}

pub(crate) struct DirectoryHasEntries(pub(crate) bool);

impl From<&Path> for DirectoryHasEntries {
    fn from(path: &Path) -> Self {
        Self(std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some()))
    }
}

#[cfg(any(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    test
))]
pub(crate) struct RestrictedFileWritten(pub(crate) ());

#[cfg(any(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows")),
    test
))]
impl TryFrom<(&Path, &[u8])> for RestrictedFileWritten {
    type Error = McpCredentialStorageError;

    fn try_from((path, bytes): (&Path, &[u8])) -> Result<Self, Self::Error> {
        let Some(parent) = path.parent() else {
            return Err(McpCredentialStorageError::MissingParentPath);
        };
        SecurePath::ensure_private_dir(parent)?;
        AtomicFile::write_private(path, bytes).map_err(McpCredentialStorageError::from)?;
        Ok(Self(()))
    }
}

pub(crate) struct ProtectedFileWritten(pub(crate) ());

impl TryFrom<(&Path, &Path, &[u8])> for ProtectedFileWritten {
    type Error = io::Error;

    fn try_from((root, path, bytes): (&Path, &Path, &[u8])) -> io::Result<Self> {
        let Some(parent) = path.parent() else {
            return Err(io::Error::other("Vmux Safe Storage path has no parent"));
        };
        SecurePath::ensure_private_dir(parent)?;
        SecurePath::restrict_dir(root)?;
        AtomicFile::write_private(path, bytes)?;
        Ok(Self(()))
    }
}

pub(crate) struct McpBackendHandle(pub(crate) McpCredentialBackend);

pub(crate) struct McpAccountLoaded(pub(crate) Option<McpOauthCredentials>);

pub(crate) struct McpAccountStored(pub(crate) ());

pub(crate) struct McpAccountRemoved(pub(crate) ());

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl From<&ProfilePaths> for McpBackendHandle {
    fn from(paths: &ProfilePaths) -> Self {
        Self(SafeStorageContext::at(paths.application_data()))
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str)> for McpAccountLoaded {
    type Error = McpCredentialStorageError;

    fn try_from(
        (backend, _paths, account): (&McpCredentialBackend, &ProfilePaths, &str),
    ) -> Result<Self, Self::Error> {
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let Some(envelope) = file.read()? else {
            return Ok(Self(None));
        };
        let plaintext = SafeStorage::open_mcp(backend, account, &envelope)?;
        McpOauthCredentials::try_from(plaintext.as_slice())
            .map(Some)
            .map(Self)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str, &[u8])> for McpAccountStored {
    type Error = McpCredentialStorageError;

    fn try_from(
        (backend, _paths, account, bytes): (&McpCredentialBackend, &ProfilePaths, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        McpOauthCredentials::try_from(bytes)?;
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let envelope = SafeStorage::seal_mcp(backend, account, bytes)?;
        file.write(&envelope)
            .map_err(McpCredentialStorageError::from)?;
        Ok(Self(()))
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str)> for McpAccountRemoved {
    type Error = McpCredentialStorageError;

    fn try_from(
        (backend, _paths, account): (&McpCredentialBackend, &ProfilePaths, &str),
    ) -> Result<Self, Self::Error> {
        backend
            .protected_file(
                PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
            )
            .remove()
            .map_err(McpCredentialStorageError::from)?;
        Ok(Self(()))
    }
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

        let _ =
            RestrictedFileWritten::try_from((path.as_path(), br#"{"token":"first"}"#.as_slice()))
                .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"token":"first"}"#);

        #[cfg(unix)]
        let first_inode = {
            let meta = std::fs::metadata(&path).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            meta.ino()
        };

        let _ =
            RestrictedFileWritten::try_from((path.as_path(), br#"{"token":"second"}"#.as_slice()))
                .unwrap();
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
