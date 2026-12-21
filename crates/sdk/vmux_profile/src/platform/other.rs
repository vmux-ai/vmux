use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(all(test, unix))]
use zeroize::Zeroizing;

#[cfg(unix)]
use super::unix::UnixPlatform;
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::ProfilePaths;
use crate::driver::fs::ProfileFsDriver;
use crate::mcp_credentials::McpOauthCredentials;
use crate::safe_storage::SafeStorageName;
#[cfg(all(test, unix))]
use crate::safe_storage::{SafeStorageContext, SafeStorageError};

pub(crate) struct Platform;

impl ProfilePlatform for Platform {
    fn data_base(home: PathBuf) -> PathBuf {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"))
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        #[cfg(target_os = "ios")]
        {
            Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support"))
        }
        #[cfg(not(target_os = "ios"))]
        {
            std::env::var_os("XDG_DATA_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
                })
        }
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        #[cfg(unix)]
        UnixPlatform::apply_nofollow_nonblock(options);
        #[cfg(not(unix))]
        let _ = options;
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            UnixPlatform::create_browser_profile_link(source, destination)
        }
        #[cfg(not(unix))]
        {
            let _ = (source, destination);
            Ok(())
        }
    }

    fn restrict_directory(path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            UnixPlatform::restrict_directory(path)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        #[cfg(unix)]
        {
            UnixPlatform::downgrade_lock_to_shared(file)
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

    #[cfg(all(test, unix))]
    fn read_safe_storage_root(
        _context: &SafeStorageContext,
        _silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        Err(SafeStorageError::DesktopProcessRequired)
    }

    #[cfg(all(test, unix))]
    fn write_safe_storage_root(
        _context: &SafeStorageContext,
        _payload: &[u8],
    ) -> Result<(), SafeStorageError> {
        Err(SafeStorageError::DesktopProcessRequired)
    }

    #[cfg(all(test, unix))]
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
    ) -> Result<Option<McpOauthCredentials>, String> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        let Some(bytes) =
            ProfileFsDriver::read_optional(&path).map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        McpOauthCredentials::try_from(bytes.as_slice()).map(Some)
    }

    fn store_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        ProfileFsDriver::write_restricted(&path, bytes)
    }

    fn remove_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), String> {
        let path = paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)));
        ProfileFsDriver::remove_optional(&path).map_err(|error| error.to_string())
    }
}
