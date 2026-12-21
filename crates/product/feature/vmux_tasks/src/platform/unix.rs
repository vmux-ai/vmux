use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

use crate::platform::TasksPlatform;

pub(crate) struct Host;

impl TasksPlatform for Host {
    fn apply_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }

    fn apply_create_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW);
    }
}
