use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::platform::PathPlatform;

pub(crate) struct Host;

impl PathPlatform for Host {
    fn mode_permissions(mode: u32) -> Option<Permissions> {
        Some(Permissions::from_mode(mode))
    }

    fn sync_parent_dir(parent: &Path) -> io::Result<()> {
        File::open(parent)?.sync_all()
    }

    fn apply_regular_open_flags(options: &mut OpenOptions, follow_symlinks: bool) {
        let flags = if follow_symlinks {
            libc::O_NONBLOCK
        } else {
            libc::O_NOFOLLOW | libc::O_NONBLOCK
        };
        options.custom_flags(flags);
    }

    fn is_executable(path: &Path) -> bool {
        path.is_file()
            && path
                .metadata()
                .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    }

    fn executable_candidates(directory: &Path, command: &str) -> Vec<PathBuf> {
        vec![directory.join(command)]
    }

    fn home_dir() -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn fallback_executable_dirs() -> &'static [&'static str] {
        &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
    }

    fn file_url_to_path(decoded: &str) -> Option<PathBuf> {
        let path = PathBuf::from(decoded);
        path.is_absolute().then_some(path)
    }
}
