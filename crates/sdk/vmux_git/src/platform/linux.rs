use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

#[cfg(feature = "desktop")]
use bevy_app::App;

use super::GitPlatform;
use super::unix::{UnixGitPlatform, UnixHost};
use crate::core::repository::GitError;

pub(crate) struct Host;

impl GitPlatform for Host {
    fn metadata_identity(metadata: &Metadata) -> (u64, u64) {
        UnixHost::metadata_identity(metadata)
    }

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64) {
        UnixHost::metadata_marker(metadata)
    }

    fn lock_worktree_file(file: &File) -> Result<(), GitError> {
        UnixHost::lock_worktree_file(file)
    }

    fn unlock_worktree_file(file: &File) {
        UnixHost::unlock_worktree_file(file);
    }

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        UnixHost::apply_regular_read_flags(options);
    }

    fn configure_process_group(command: &mut Command) {
        UnixHost::configure_process_group(command);
    }

    fn kill_process_group(child: &mut Child) {
        UnixHost::kill_process_group(child);
    }

    fn path_bytes(path: &Path) -> Vec<u8> {
        UnixHost::path_bytes(path)
    }

    fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        UnixHost::path_from_bytes(bytes)
    }

    fn index_path_spec(target: &Path) -> OsString {
        UnixHost::index_path_spec(target)
    }

    #[cfg(feature = "host")]
    fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()> {
        let source = UnixHost::path_argument(source)?;
        let destination = UnixHost::path_argument(destination)?;
        let result = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result == 0 {
            return Ok(());
        }
        Err(io::Error::last_os_error())
    }

    #[cfg(feature = "desktop")]
    fn register_desktop_page(_app: &mut App) {}
}
