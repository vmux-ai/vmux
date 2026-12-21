use std::fs::OpenOptions;
#[cfg(feature = "app")]
use std::fs::{File, Permissions};
use std::io;
#[cfg(not(feature = "app"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "app")]
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(super) struct UnixHost;

impl UnixHost {
    pub(super) fn prepare_regular_read(_path: &Path, options: &mut OpenOptions) -> io::Result<()> {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Ok(())
    }

    #[cfg(feature = "app")]
    pub(super) fn restrict_directory(path: &Path) -> io::Result<()> {
        std::fs::set_permissions(path, Permissions::from_mode(0o700))
    }

    #[cfg(feature = "app")]
    pub(super) fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        file.read_at(buf, offset)
    }
}
