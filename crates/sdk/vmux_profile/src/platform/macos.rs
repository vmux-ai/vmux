use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
#[cfg(feature = "ecs")]
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use vmux_secret::{KeychainBytes, KeychainExists, KeychainStored};

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "ecs")]
use super::RelocatedNoReplace;
#[cfg(feature = "ecs")]
use super::unix::DirectoryAnchor;
#[cfg(feature = "logging")]
use super::unix::UnixNofollowNonblock;
use super::unix::{
    UnixAccountLock, UnixBrowserProfileLink, UnixExistingAccountEnvelope, UnixLockDowngraded,
};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, SafeStorageRootData, SafeStorageRootExistsSilently,
    SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::{Product, RemoteAppPaths};

const ROOT_SERVICE: &str = Product::KEYCHAIN_SERVICE;
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::KEYCHAIN_LABEL;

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
        home.0.join("Library/Application Support")
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let home = vmux_path::UserHome::try_from(())?;
        let base = PathBuf::from(home).join("Library/Application Support");
        Ok(Self::from(base.join(Product::REMOTE_DATA_NAME)))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        let _ = UnixNofollowNonblock::from(options);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        UnixBrowserProfileLink::try_from((source, destination)).map(|_| Self(()))
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        UnixLockDowngraded::try_from(file).map(|downgraded| Self(downgraded.0))
    }
}

#[cfg(feature = "ecs")]
impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let source = DirectoryAnchor::try_from(source)?;
        let target = DirectoryAnchor::try_from(target)?;
        let status = unsafe {
            libc::renameatx_np(
                source.directory.as_raw_fd(),
                source.name.as_ptr(),
                target.directory.as_raw_fd(),
                target.name.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if status == 0 {
            Ok(Self(()))
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl TryFrom<(&Path, &Path)> for ExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, file_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixExistingAccountEnvelope::try_from((context_dir, file_path))
            .map(|envelope| Self(envelope.0))
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountLock::try_from((context_dir, lock_path)).map(|lock| Self(lock.0))
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        <()>::try_from(context)?;
        KeychainBytes::try_from((ROOT_SERVICE, ROOT_ACCOUNT, Some(ROOT_LABEL), silent))
            .map(|loaded| Self(loaded.0))
            .map_err(|error| {
                SafeStorageError::KeychainDenied(format!(
                    "failed to unlock Vmux Safe Storage: {error}"
                ))
            })
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        <()>::try_from(context)?;
        let _ = KeychainStored::try_from((ROOT_SERVICE, ROOT_ACCOUNT, Some(ROOT_LABEL), payload))
            .map_err(|error| {
            SafeStorageError::KeychainDenied(format!(
                "failed to store Vmux Safe Storage root key: {error}"
            ))
        })?;
        Ok(Self(()))
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        Self(KeychainExists::from((ROOT_SERVICE, ROOT_ACCOUNT)).0)
    }
}
