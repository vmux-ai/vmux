use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::PathPlatform;

pub(crate) struct Host;

impl PathPlatform for Host {
    fn set_permissions_mode(_path: &Path, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    fn set_file_permissions_mode(_file: &File, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    fn create_dir_all_with_mode(path: &Path, _mode: u32) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn apply_create_mode(_options: &mut OpenOptions, _mode: u32) {}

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
        ["HOME", "USERPROFILE"]
            .into_iter()
            .find_map(|key| std::env::var_os(key).filter(|value| !value.is_empty()))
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
