use std::env;
use std::ffi::OsString;
use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "ecs")]
use super::RelocatedNoReplace;
#[cfg(all(unix, feature = "logging"))]
use super::unix::UnixNofollowNonblock;
#[cfg(unix)]
use super::unix::{
    UnixAccountLock, UnixBrowserProfileLink, UnixExistingAccountEnvelope, UnixLockDowngraded,
};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, McpAccountLoadRequest, McpAccountRemoved, McpAccountStored,
    McpBackendHandle, McpCredentialBackend, NativeHome, RestrictedFileWritten, SafeStorageRootData,
    SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::storage::fs::{OptionalProtectedBytes, RemovedOptionalFile};
use crate::{Paths, Product, RemoteAppPaths, StateDirectory};

struct OtherXdgDataHome(Option<OsString>);

impl Default for OtherXdgDataHome {
    fn default() -> Self {
        Self(env::var_os("XDG_DATA_HOME"))
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        Self(
            vmux_path::UserHome::try_from(())
                .ok()
                .map_or_else(|| PathBuf::from("/"), PathBuf::from),
        )
    }
}

impl From<DataBase<'_>> for PathBuf {
    fn from(home: DataBase<'_>) -> Self {
        OtherXdgDataHome::default()
            .0
            .map(Self::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.0.join(".local/share"))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        #[cfg(target_os = "ios")]
        let base = vmux_path::UserHome::try_from(())
            .ok()
            .map(|home| PathBuf::from(home).join("Library/Application Support"));
        #[cfg(not(target_os = "ios"))]
        let base = OtherXdgDataHome::default()
            .0
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                vmux_path::UserHome::try_from(())
                    .ok()
                    .map(|home| PathBuf::from(home).join(".local/share"))
            });
        let base = base.ok_or(())?;
        Ok(Self::from(base.join(Product::REMOTE_DATA_NAME)))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        #[cfg(unix)]
        let _ = UnixNofollowNonblock::from(options);
        #[cfg(not(unix))]
        let _ = options;
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        #[cfg(unix)]
        {
            UnixBrowserProfileLink::try_from((source, destination)).map(|_| Self(()))
        }
        #[cfg(not(unix))]
        {
            let _ = (source, destination);
            Ok(Self(()))
        }
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        #[cfg(unix)]
        {
            UnixLockDowngraded::try_from(file).map(|downgraded| Self(downgraded.0))
        }
        #[cfg(not(unix))]
        {
            file.unlock()?;
            Ok(Self(false))
        }
    }
}

#[cfg(feature = "ecs")]
impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((_source, _target): (&Path, &Path)) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace rename is unsupported on this platform",
        ))
    }
}

impl TryFrom<(&Path, &Path)> for ExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, file_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        #[cfg(unix)]
        {
            UnixExistingAccountEnvelope::try_from((context_dir, file_path))
                .map(|envelope| Self(envelope.0))
        }
        #[cfg(not(unix))]
        {
            let _ = (context_dir, file_path);
            Err(AccountCredentialsError::UnsupportedPlatform)
        }
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        #[cfg(unix)]
        {
            UnixAccountLock::try_from((context_dir, lock_path)).map(|lock| Self(lock.0))
        }
        #[cfg(not(unix))]
        {
            let _ = (context_dir, lock_path);
            Err(AccountCredentialsError::UnsupportedPlatform)
        }
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((_context, _silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        Err(SafeStorageError::DesktopProcessRequired)
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((_context, _payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        Err(SafeStorageError::DesktopProcessRequired)
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        Self(false)
    }
}

impl From<&Paths> for McpBackendHandle {
    fn from(_paths: &Paths) -> Self {
        Self(())
    }
}

impl TryFrom<McpAccountLoadRequest<'_>> for Option<McpOauthCredentials> {
    type Error = McpCredentialStorageError;

    fn try_from(
        McpAccountLoadRequest(_backend, paths, account): McpAccountLoadRequest<'_>,
    ) -> Result<Self, Self::Error> {
        let path = PathBuf::from(StateDirectory(paths))
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::from(account).0));
        let Some(bytes) = OptionalProtectedBytes::try_from(path.as_path())?.0 else {
            return Ok(None);
        };
        McpOauthCredentials::try_from(bytes.as_slice()).map(Some)
    }
}

impl TryFrom<(&McpCredentialBackend, &Paths, &str, &[u8])> for McpAccountStored {
    type Error = McpCredentialStorageError;

    fn try_from(
        (_backend, paths, account, bytes): (&McpCredentialBackend, &Paths, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let path = PathBuf::from(StateDirectory(paths))
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::from(account).0));
        let _ = RestrictedFileWritten::try_from((path.as_path(), bytes))?;
        Ok(Self)
    }
}

impl TryFrom<(&McpCredentialBackend, &Paths, &str)> for McpAccountRemoved {
    type Error = McpCredentialStorageError;

    fn try_from(
        (_backend, paths, account): (&McpCredentialBackend, &Paths, &str),
    ) -> Result<Self, Self::Error> {
        let path = PathBuf::from(StateDirectory(paths))
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::from(account).0));
        RemovedOptionalFile::try_from(path.as_path()).map_err(McpCredentialStorageError::from)?;
        Ok(Self)
    }
}
