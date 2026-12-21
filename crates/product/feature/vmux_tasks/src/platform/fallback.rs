use std::fs::OpenOptions;

use crate::platform::TasksPlatform;

pub(crate) struct Host;

impl TasksPlatform for Host {
    fn apply_read_flags(_options: &mut OpenOptions) {}

    fn apply_create_flags(_options: &mut OpenOptions) {}
}
