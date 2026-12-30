use std::fs::OpenOptions;

use super::{TaskCreateFlags, TaskReadFlags};

impl From<&mut OpenOptions> for TaskReadFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl From<&mut OpenOptions> for TaskCreateFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}
