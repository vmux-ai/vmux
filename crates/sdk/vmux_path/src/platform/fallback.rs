use std::fs::{OpenOptions, Permissions};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::PathPlatform;

pub(crate) struct Host;

impl PathPlatform for Host {
    fn mode_permissions(_mode: u32) -> Option<Permissions> {
        None
    }

    fn sync_parent_dir(_parent: &Path) -> io::Result<()> {
        Ok(())
    }

    fn apply_regular_open_flags(_options: &mut OpenOptions, _follow_symlinks: bool) {}

    fn is_executable(path: &Path) -> bool {
        path.is_file()
    }

    fn executable_candidates(directory: &Path, command: &str) -> Vec<PathBuf> {
        vec![directory.join(command)]
    }

    fn home_dir() -> Option<PathBuf> {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    }

    fn fallback_executable_dirs() -> &'static [&'static str] {
        &[]
    }

    fn file_url_to_path(decoded: &str) -> Option<PathBuf> {
        let path = PathBuf::from(decoded);
        path.is_absolute().then_some(path)
    }
}
