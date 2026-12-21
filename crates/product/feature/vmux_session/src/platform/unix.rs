#[cfg(feature = "app")]
use std::fs::Permissions;
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(not(feature = "app"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "app")]
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(super) fn open_regular_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::other("source is not a regular file"));
    }
    Ok(file)
}

#[cfg(feature = "app")]
pub(super) fn restrict_directory(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(0o700))
}

#[cfg(feature = "app")]
pub(super) fn read_file_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    file.read_at(buf, offset)
}
