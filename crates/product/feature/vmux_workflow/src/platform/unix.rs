use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

use crate::platform::WorkflowPlatform;

pub(crate) struct Host;

impl WorkflowPlatform for Host {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn configure_process_group(cmd: &mut Command) {
        cmd.process_group(0);
    }

    fn kill_process_tree(child: &mut Child) {
        if let Ok(pid) = i32::try_from(child.id())
            && pid > 0
        {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = child.kill();
    }
}
