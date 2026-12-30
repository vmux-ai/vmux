#[cfg(feature = "app")]
use std::fs::File;
use std::fs::OpenOptions;
#[cfg(feature = "app")]
use std::io;
#[cfg(not(feature = "app"))]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "app")]
use std::os::unix::fs::{FileExt, OpenOptionsExt};

pub(super) struct UnixRegularReadFlags;

impl From<&mut OpenOptions> for UnixRegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self
    }
}

#[cfg(feature = "app")]
pub(super) struct UnixReadAt(pub(super) usize);

#[cfg(feature = "app")]
impl TryFrom<(&File, &mut [u8], u64)> for UnixReadAt {
    type Error = io::Error;

    fn try_from((file, buf, offset): (&File, &mut [u8], u64)) -> io::Result<Self> {
        file.read_at(buf, offset).map(Self)
    }
}
