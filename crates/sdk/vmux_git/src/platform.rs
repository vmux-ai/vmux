use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

#[cfg(feature = "desktop")]
use bevy_app::App;

use crate::core::repository::GitError;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;

pub(crate) trait GitPlatform {
    fn metadata_identity(metadata: &Metadata) -> (u64, u64);

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64);

    fn lock_worktree_file(file: &File) -> Result<(), GitError>;

    fn unlock_worktree_file(file: &File);

    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn configure_process_group(command: &mut Command);

    fn kill_process_group(child: &mut Child);

    fn path_bytes(path: &Path) -> Vec<u8>;

    fn path_from_bytes(bytes: &[u8]) -> PathBuf;

    fn index_path_spec(target: &Path) -> OsString;

    #[cfg(feature = "host")]
    fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()>;

    #[cfg(feature = "desktop")]
    fn register_desktop_page(app: &mut App);
}
