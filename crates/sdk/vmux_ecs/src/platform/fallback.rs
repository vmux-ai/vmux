use std::fs::OpenOptions;

use super::EcsPlatform;

pub(crate) struct Host;

impl EcsPlatform for Host {
    fn apply_nonblock_read_flags(_options: &mut OpenOptions) {}

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(_options: &mut OpenOptions) {}
}
