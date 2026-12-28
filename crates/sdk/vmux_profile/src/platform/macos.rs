use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use vmux_secret::{KeychainBytes, KeychainExists, KeychainStored};

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "logging")]
use super::unix::UnixOpenFlags;
use super::unix::{DirectoryAnchor, UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, RelocatedNoReplace, SafeStorageRootData,
    SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::{Product, RemoteAppPaths};

const ROOT_SERVICE: &str = Product::keychain_service();
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::keychain_label();

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        Self(vmux_path::UserHome::current().map_or_else(|| PathBuf::from("/"), PathBuf::from))
    }
}

impl From<PathBuf> for DataBase {
    fn from(home: PathBuf) -> Self {
        Self(home.join("Library/Application Support"))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let home = vmux_path::UserHome::current().ok_or(())?;
        let base = PathBuf::from(home).join("Library/Application Support");
        Ok(Self::at(base.join(Product::remote_data_name())))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        UnixPath::new(source).create_browser_profile_link(destination)?;
        Ok(Self(()))
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        UnixFileDescriptor::of(file)
            .downgrade_lock_to_shared()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let source = DirectoryAnchor::open(source)?;
        let target = DirectoryAnchor::open(target)?;
        let status = unsafe {
            libc::renameatx_np(
                source.raw_fd(),
                source.name_ptr(),
                target.raw_fd(),
                target.name_ptr(),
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
        UnixAccountFile::new(context_dir, file_path)
            .read_existing_envelope()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountFile::new(context_dir, lock_path)
            .acquire_lock()
            .map(Self)
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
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
        context.require_desktop_process()?;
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
