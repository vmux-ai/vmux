use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

pub(super) struct UnixRegularReadFlags(i32);

impl UnixRegularReadFlags {
    pub(super) const NOFOLLOW_NONBLOCK: Self = Self(libc::O_NONBLOCK | libc::O_NOFOLLOW);

    pub(super) fn apply(self, options: &mut OpenOptions) {
        options.custom_flags(self.0);
    }
}
