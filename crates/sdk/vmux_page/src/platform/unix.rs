use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

pub(super) struct UnixRegularReadFlags(i32);

impl From<&mut OpenOptions> for UnixRegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        let flags = Self(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        options.custom_flags(flags.0);
        flags
    }
}
