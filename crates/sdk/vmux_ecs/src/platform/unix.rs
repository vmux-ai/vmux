use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

use super::EcsPlatform;

pub(crate) struct Host;

impl EcsPlatform for Host {
    fn apply_nonblock_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
}
