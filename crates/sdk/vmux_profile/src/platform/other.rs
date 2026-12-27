use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(all(unix, feature = "logging"))]
use super::unix::UnixOpenFlags;
#[cfg(unix)]
use super::unix::{UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, McpAccountLoaded, McpAccountRemoved, McpAccountStored,
    McpBackendHandle, McpCredentialBackend, NativeHome, RelocatedNoReplace, RestrictedFileWritten,
    SafeStorageRootData, SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::storage::fs::ProfileFs;
use crate::{Product, ProfilePaths, RemoteAppPaths};

struct OtherXdgDataHome(Option<std::ffi::OsString>);

impl OtherXdgDataHome {
    fn read() -> Self {
        Self(std::env::var_os("XDG_DATA_HOME"))
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        Self(vmux_path::UserHome::current().map_or_else(|| PathBuf::from("/"), PathBuf::from))
    }
}

impl From<PathBuf> for DataBase {
    fn from(home: PathBuf) -> Self {
        Self(
            OtherXdgDataHome::read()
                .0
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(".local/share")),
        )
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        #[cfg(target_os = "ios")]
        let base = vmux_path::UserHome::current()
            .map(|home| PathBuf::from(home).join("Library/Application Support"));
        #[cfg(not(target_os = "ios"))]
        let base = OtherXdgDataHome::read()
            .0
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                vmux_path::UserHome::current().map(|home| PathBuf::from(home).join(".local/share"))
            });
        let base = base.ok_or(())?;
        Ok(Self::at(base.join(Product::remote_data_name())))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        #[cfg(unix)]
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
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
            UnixPath::new(source).create_browser_profile_link(destination)?;
            Ok(Self(()))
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
            UnixFileDescriptor::of(file)
                .downgrade_lock_to_shared()
                .map(Self)
        }
        #[cfg(not(unix))]
        {
            file.unlock()?;
            Ok(Self(false))
        }
    }
}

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
            UnixAccountFile::new(context_dir, file_path)
                .read_existing_envelope()
                .map(Self)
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
            UnixAccountFile::new(context_dir, lock_path)
                .acquire_lock()
                .map(Self)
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

impl From<&ProfilePaths> for McpBackendHandle {
    fn from(_paths: &ProfilePaths) -> Self {
        Self(())
    }
}

impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str)> for McpAccountLoaded {
    type Error = McpCredentialStorageError;

    fn try_from(
        (_backend, paths, account): (&McpCredentialBackend, &ProfilePaths, &str),
    ) -> Result<Self, Self::Error> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        let Some(bytes) = ProfileFs::read_optional(&path)? else {
            return Ok(Self(None));
        };
        McpOauthCredentials::try_from(bytes.as_slice())
            .map(Some)
            .map(Self)
    }
}

impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str, &[u8])> for McpAccountStored {
    type Error = McpCredentialStorageError;

    fn try_from(
        (_backend, paths, account, bytes): (&McpCredentialBackend, &ProfilePaths, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        let _ = RestrictedFileWritten::try_from((path.as_path(), bytes))?;
        Ok(Self(()))
    }
}

impl TryFrom<(&McpCredentialBackend, &ProfilePaths, &str)> for McpAccountRemoved {
    type Error = McpCredentialStorageError;

    fn try_from(
        (_backend, paths, account): (&McpCredentialBackend, &ProfilePaths, &str),
    ) -> Result<Self, Self::Error> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        ProfileFs::remove_optional(&path).map_err(McpCredentialStorageError::from)?;
        Ok(Self(()))
    }
}
