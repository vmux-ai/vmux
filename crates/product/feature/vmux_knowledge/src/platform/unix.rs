use std::fs::{OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use super::KnowledgePlatform;

pub(crate) struct Platform;

impl KnowledgePlatform for Platform {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }

    fn apply_import_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }

    fn apply_privacy(path: &Path, mode: u32) -> io::Result<()> {
        std::fs::set_permissions(path, Permissions::from_mode(mode))
    }

    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool {
        true
    }

    #[cfg(feature = "host")]
    fn create_symlink(original: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }
}
