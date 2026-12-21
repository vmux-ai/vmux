use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

pub(super) struct UnixPlatform;

impl UnixPlatform {
    pub(super) fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
}
