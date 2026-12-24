use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

#[cfg(all(unix, feature = "logging"))]
use super::unix::UnixOpenFlags;
#[cfg(unix)]
use super::unix::{UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::ProfilePaths;
use crate::account_credentials::AccountCredentialsError;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::storage::fs::ProfileFs;

struct OtherXdgDataHome(Option<std::ffi::OsString>);

impl OtherXdgDataHome {
    fn read() -> Self {
        Self(std::env::var_os("XDG_DATA_HOME"))
    }
}

pub(crate) struct Platform;

impl ProfilePlatform for Platform {
    fn native_home() -> PathBuf {
        vmux_path::UserHome::current().map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }

    fn data_base(home: PathBuf) -> PathBuf {
        OtherXdgDataHome::read()
            .0
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"))
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        #[cfg(target_os = "ios")]
        {
            Some(PathBuf::from(vmux_path::UserHome::current()?).join("Library/Application Support"))
        }
        #[cfg(not(target_os = "ios"))]
        {
            OtherXdgDataHome::read()
                .0
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    vmux_path::UserHome::current()
                        .map(|home| PathBuf::from(home).join(".local/share"))
                })
        }
    }

    #[cfg(feature = "logging")]
    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        #[cfg(unix)]
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
        #[cfg(not(unix))]
        let _ = options;
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            UnixPath::new(source).create_browser_profile_link(destination)
        }
        #[cfg(not(unix))]
        {
            let _ = (source, destination);
            Ok(())
        }
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        #[cfg(unix)]
        {
            UnixFileDescriptor::of(file).downgrade_lock_to_shared()
        }
        #[cfg(not(unix))]
        {
            file.unlock()?;
            Ok(false)
        }
    }

    fn relocate_no_replace(_source: &Path, _target: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace rename is unsupported on this platform",
        ))
    }

    fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, AccountCredentialsError> {
        #[cfg(unix)]
        {
            UnixAccountFile::new(context_dir, file_path).read_existing_envelope()
        }
        #[cfg(not(unix))]
        {
            let _ = (context_dir, file_path);
            Err(AccountCredentialsError::UnsupportedPlatform)
        }
    }

    fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, AccountCredentialsError> {
        #[cfg(unix)]
        {
            UnixAccountFile::new(context_dir, lock_path).acquire_lock()
        }
        #[cfg(not(unix))]
        {
            let _ = (context_dir, lock_path);
            Err(AccountCredentialsError::UnsupportedPlatform)
        }
    }

    fn read_safe_storage_root(
        _context: &SafeStorageContext,
        _silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        Err(SafeStorageError::DesktopProcessRequired)
    }

    fn write_safe_storage_root(
        _context: &SafeStorageContext,
        _payload: &[u8],
    ) -> Result<(), SafeStorageError> {
        Err(SafeStorageError::DesktopProcessRequired)
    }

    fn safe_storage_root_exists_silently() -> bool {
        false
    }
}

impl McpCredentialPlatform for Platform {
    type Backend = ();

    fn create_backend(_paths: &ProfilePaths) -> Self::Backend {}

    fn load_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<Option<McpOauthCredentials>, McpCredentialStorageError> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        let Some(bytes) = ProfileFs::read_optional(&path)? else {
            return Ok(None);
        };
        McpOauthCredentials::try_from(bytes.as_slice()).map(Some)
    }

    fn store_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), McpCredentialStorageError> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        Self::write_restricted(&path, bytes)
    }

    fn remove_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), McpCredentialStorageError> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        ProfileFs::remove_optional(&path).map_err(McpCredentialStorageError::from)
    }
}
