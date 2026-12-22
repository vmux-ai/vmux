use std::fs::{OpenOptions, Permissions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(any(unix, windows)))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(windows)]
pub(crate) use windows::Host;

#[cfg(not(any(unix, windows)))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub(crate) trait PathPlatform {
    fn mode_permissions(mode: u32) -> Option<Permissions>;
    fn sync_parent_dir(parent: &Path) -> io::Result<()>;
    fn apply_regular_open_flags(options: &mut OpenOptions, follow_symlinks: bool);
    fn is_executable(path: &Path) -> bool;
    fn executable_candidates(directory: &Path, command: &str) -> Vec<PathBuf>;
    fn home_dir() -> Option<PathBuf>;
    fn fallback_executable_dirs() -> &'static [&'static str];
    fn file_url_to_path(decoded: &str) -> Option<PathBuf>;
}
