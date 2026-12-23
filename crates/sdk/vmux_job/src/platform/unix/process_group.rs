use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use super::Deadline;

pub(super) struct ChildHandle {
    pub(super) child: Option<Child>,
    pub(super) reaped: bool,
    pub(super) group_cleaned: bool,
    pub(super) grace: Duration,
}

impl Drop for ChildHandle {
    fn drop(&mut self) {
        ProcessGroup::reap_handle(self);
    }
}

pub struct ProcessGroup(libc::pid_t);

impl ProcessGroup {
    pub fn of(pid: u32) -> io::Result<Self> {
        let pid = libc::pid_t::try_from(pid).map_err(|_| io::Error::other("invalid child PID"))?;
        if pid <= 1 {
            return Err(io::Error::other("invalid child PID"));
        }
        Ok(Self(pid))
    }

    pub fn alive(pid: i32) -> bool {
        pid > 0 && unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
    }

    pub fn kill_pid(pid: u32) {
        if let Ok(group) = Self::of(pid) {
            let _ = group.kill();
        }
    }

    pub fn terminate(&self) -> io::Result<()> {
        self.signal(libc::SIGTERM)
    }

    pub fn kill(&self) -> io::Result<()> {
        self.signal(libc::SIGKILL)
    }

    pub(super) fn reap_handle(handle: &mut ChildHandle) {
        if handle.reaped && handle.group_cleaned {
            return;
        }
        let Some(child) = handle.child.as_mut() else {
            return;
        };
        if handle.reaped {
            Self::kill_pid(child.id());
            handle.group_cleaned = true;
            return;
        }
        if Self::terminate_then_kill(child, handle.grace).is_ok() {
            handle.reaped = true;
            handle.group_cleaned = true;
        }
    }

    pub fn terminate_then_kill(child: &mut Child, grace: Duration) -> io::Result<ExitStatus> {
        let group = Self::of(child.id()).ok();
        let kill_group = || {
            if let Some(group) = &group {
                let _ = group.kill();
            }
        };
        if let Some(status) = child.try_wait()? {
            kill_group();
            return Ok(status);
        }
        if !grace.is_zero() {
            if let Some(group) = &group {
                let _ = group.terminate();
            }
            let deadline = Deadline::after(grace.min(Duration::from_secs(3600)));
            while !deadline.reached() {
                if let Some(status) = child.try_wait()? {
                    kill_group();
                    return Ok(status);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        kill_group();
        let _ = child.kill();
        child.wait()
    }

    fn signal(&self, signal: i32) -> io::Result<()> {
        if unsafe { libc::kill(-self.0, signal) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(error)
    }
}
