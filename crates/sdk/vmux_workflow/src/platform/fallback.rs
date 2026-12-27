use std::process::Command;

use super::{ProcessGroupConfig, ProcessGroupKill};

impl From<&mut Command> for ProcessGroupConfig {
    fn from(_cmd: &mut Command) -> Self {
        Self(())
    }
}

impl From<u32> for ProcessGroupKill {
    fn from(_pid: u32) -> Self {
        Self(())
    }
}
