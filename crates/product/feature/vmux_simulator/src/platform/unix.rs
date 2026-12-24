use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};

pub(super) struct UnixChild<'a>(pub(super) &'a Child);

impl UnixChild<'_> {
    pub(super) fn interrupt(&self) {
        let pid = self.0.id() as libc::pid_t;
        let _ = unsafe { libc::kill(pid, libc::SIGINT) };
    }

    pub(super) fn kill_process_group(&self) {
        let pid = self.0.id() as libc::pid_t;
        if pid > 0 {
            let _ = unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
    }
}

pub(super) struct UnixExitStatus(pub(super) ExitStatus);

impl UnixExitStatus {
    pub(super) fn was_interrupted(self) -> bool {
        self.0.signal() == Some(libc::SIGINT)
    }
}

pub(super) struct UnixProcessGroup(i32);

impl UnixProcessGroup {
    pub(super) const OWN: Self = Self(0);

    pub(super) fn configure(self, command: &mut Command) {
        command.process_group(self.0);
    }
}
