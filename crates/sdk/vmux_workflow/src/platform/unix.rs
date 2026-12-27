use std::os::unix::process::CommandExt;
use std::process::Command;

use libc::{SIGKILL, kill, pid_t};

use super::{ProcessGroupConfig, ProcessGroupKill};

impl From<&mut Command> for ProcessGroupConfig {
    fn from(cmd: &mut Command) -> Self {
        cmd.process_group(0);
        Self(())
    }
}

impl From<u32> for ProcessGroupKill {
    fn from(pid: u32) -> Self {
        if pid > 1
            && let Ok(pgid) = pid_t::try_from(pid)
        {
            unsafe {
                kill(-pgid, SIGKILL);
            }
        }
        Self(())
    }
}
