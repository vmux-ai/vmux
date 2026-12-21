use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "macos", all(test, unix)))]
use zeroize::Zeroizing;

use crate::ProfilePaths;
use crate::mcp_credentials::McpOauthCredentials;
#[cfg(any(target_os = "macos", all(test, unix)))]
use crate::safe_storage::{SafeStorageContext, SafeStorageError};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;
#[cfg(unix)]
mod unix;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::Platform;

pub(crate) type McpCredentialBackend = <Platform as McpCredentialPlatform>::Backend;

pub(crate) trait ProfilePlatform {
    fn data_base(home: PathBuf) -> PathBuf;

    fn remote_app_data_base() -> Option<PathBuf>;

    fn apply_nofollow_nonblock(options: &mut OpenOptions);

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()>;

    fn restrict_directory(path: &Path) -> io::Result<()>;

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool>;

    fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()>;

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn read_safe_storage_root(
        context: &SafeStorageContext,
        silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError>;

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn write_safe_storage_root(
        context: &SafeStorageContext,
        payload: &[u8],
    ) -> Result<(), SafeStorageError>;

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn safe_storage_root_exists_silently() -> bool;
}

pub(crate) trait McpCredentialPlatform {
    type Backend: Clone;

    fn create_backend(paths: &ProfilePaths) -> Self::Backend;

    fn load_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<Option<McpOauthCredentials>, String>;

    fn store_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), String>;

    fn remove_account(
        backend: &Self::Backend,
        paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), String>;
}
