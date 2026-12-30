use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;

use super::{TaskCreateFlags, TaskReadFlags};

impl From<&mut OpenOptions> for TaskReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        Self(())
    }
}

impl From<&mut OpenOptions> for TaskCreateFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW);
        Self(())
    }
}
