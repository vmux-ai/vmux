use std::fs::{OpenOptions, Permissions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait PathPlatform {
    fn mode_permissions(mode: u32) -> Option<Permissions>;
    fn sync_parent_dir(parent: &Path) -> io::Result<()>;
    fn apply_regular_open_flags(options: &mut OpenOptions, follow_symlinks: bool);
    fn is_executable(path: &Path) -> bool;
    fn home_dir() -> Option<PathBuf>;
    fn fallback_executable_dirs() -> &'static [&'static str];
}
