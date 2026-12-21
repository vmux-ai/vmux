use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

pub(super) struct UnixHost;

impl UnixHost {
    pub(super) fn apply_regular_log_open_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
}
