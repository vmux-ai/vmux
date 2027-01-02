use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};

use super::{ChildInterrupted, InterruptedStatus, ProcessGroupConfigured, ProcessGroupKilled};

impl From<&Child> for ChildInterrupted {
    fn from(child: &Child) -> Self {
        let pid = child.id() as libc::pid_t;
        let _ = unsafe { libc::kill(pid, libc::SIGINT) };
        Self(())
    }
}

impl From<ExitStatus> for InterruptedStatus {
    fn from(status: ExitStatus) -> Self {
        Self(status.signal() == Some(libc::SIGINT))
    }
}

impl From<&Child> for ProcessGroupKilled {
    fn from(child: &Child) -> Self {
        let pid = child.id() as libc::pid_t;
        if pid > 0 {
            let _ = unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
        Self(())
    }
}

impl From<&mut Command> for ProcessGroupConfigured {
    fn from(command: &mut Command) -> Self {
        command.process_group(0);
        Self(())
    }
}
