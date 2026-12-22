use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::unix::{DirectoryAnchor, UnixPlatform};
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::ProfilePaths;
use crate::mcp_credentials::McpOauthCredentials;
use crate::safe_storage::{SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::storage::fs::ProfileFs;

pub(crate) struct Platform;

impl Platform {
    fn mcp_path(paths: &ProfilePaths, account: &str) -> PathBuf {
        paths
            .profile()
            .join("mcp-credentials")
            .join(format!("{}.json", SafeStorageName::of(account)))
    }
}

impl ProfilePlatform for Platform {
    fn native_home() -> PathBuf {
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }

    fn data_base(home: PathBuf) -> PathBuf {
        UnixPlatform::xdg_data_base(home)
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        UnixPlatform::remote_app_xdg_data_base()
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixPlatform::apply_nofollow_nonblock(options);
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        UnixPlatform::create_browser_profile_link(source, destination)
    }

    fn restrict_directory(path: &Path) -> io::Result<()> {
        UnixPlatform::restrict_directory(path)
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        UnixPlatform::downgrade_lock_to_shared(file)
    }

    fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
        let source = DirectoryAnchor::open(source)?;
        let target = DirectoryAnchor::open(target)?;
        let status = unsafe {
            libc::renameat2(
                source.raw_fd(),
                source.name_ptr(),
                target.raw_fd(),
                target.name_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        UnixPlatform::read_existing_account_envelope(context_dir, file_path)
    }

    fn acquire_account_lock(context_dir: &Path, lock_path: &Path) -> Result<File, String> {
        UnixPlatform::acquire_account_lock(context_dir, lock_path)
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
    ) -> Result<Option<McpOauthCredentials>, String> {
        let Some(bytes) = ProfileFs::read_optional(&Self::mcp_path(paths, account))
            .map_err(|error| error.to_string())?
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
        Self::write_restricted(&Self::mcp_path(paths, account), bytes)
    }

    fn remove_account(
        _backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), String> {
        ProfileFs::remove_optional(&Self::mcp_path(paths, account))
            .map_err(|error| error.to_string())
    }
}
