use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};

pub(super) struct UnixHost;

impl UnixHost {
    pub(super) fn interrupt_child(child: &Child) {
        let pid = child.id() as libc::pid_t;
        let _ = unsafe { libc::kill(pid, libc::SIGINT) };
    }

    pub(super) fn was_interrupted(status: ExitStatus) -> bool {
        status.signal() == Some(libc::SIGINT)
    }

    pub(super) fn kill_process_group(child: &Child) {
        let pid = child.id() as libc::pid_t;
        if pid > 0 {
            let _ = unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
    }

    pub(super) fn configure_process_group(command: &mut Command) {
        command.process_group(0);
    }
}
