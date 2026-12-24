use std::fs::OpenOptions;
#[cfg(feature = "app")]
use std::fs::{File, Permissions};
use std::io;
#[cfg(not(feature = "app"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "app")]
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
#[cfg(feature = "app")]
use std::path::Path;

pub(super) struct UnixRegularReadFlags(i32);

impl UnixRegularReadFlags {
    pub(super) const NOFOLLOW_NONBLOCK: Self = Self(libc::O_NOFOLLOW | libc::O_NONBLOCK);

    pub(super) fn apply(self, options: &mut OpenOptions) -> io::Result<()> {
        options.custom_flags(self.0);
        Ok(())
    }
}

#[cfg(feature = "app")]
pub(super) struct UnixDirectory<'a>(pub(super) &'a Path);

#[cfg(feature = "app")]
impl UnixDirectory<'_> {
    pub(super) fn restrict(&self) -> io::Result<()> {
        std::fs::set_permissions(self.0, Permissions::from_mode(0o700))
    }
}

#[cfg(feature = "app")]
pub(super) struct UnixReadAt<'a> {
    pub(super) file: &'a File,
    pub(super) offset: u64,
}

#[cfg(feature = "app")]
impl UnixReadAt<'_> {
    pub(super) fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read_at(buf, self.offset)
    }
}
