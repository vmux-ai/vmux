use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use libc::pid_t;

use super::Deadline;

pub(super) struct ChildHandle {
    pub(super) child: Option<Child>,
    pub(super) reaped: bool,
    pub(super) group_cleaned: bool,
    pub(super) grace: Duration,
}

impl Drop for ChildHandle {
    fn drop(&mut self) {
        let _ = bool::from(self);
    }
}

impl From<&mut ChildHandle> for bool {
    fn from(handle: &mut ChildHandle) -> Self {
        if handle.reaped && handle.group_cleaned {
            return true;
        }
        let Some(child) = handle.child.as_ref() else {
            return false;
        };
        if handle.reaped {
            if let Ok(group) = ProcessGroup::try_from(child.id()) {
                let _ = <()>::try_from(&group);
            }
            handle.group_cleaned = true;
            return true;
        }
        if ExitStatus::try_from(&mut *handle).is_ok() {
            handle.reaped = true;
            handle.group_cleaned = true;
            return true;
        }
        false
    }
}

impl TryFrom<&mut ChildHandle> for ExitStatus {
    type Error = io::Error;

    fn try_from(handle: &mut ChildHandle) -> io::Result<Self> {
        let child = handle
            .child
            .as_mut()
            .ok_or_else(|| io::Error::other("owned child taken"))?;
        let group = ProcessGroup::try_from(child.id()).ok();
        let kill_group = || {
            if let Some(group) = &group {
                let _ = <()>::try_from(group);
            }
        };
        if let Some(status) = child.try_wait()? {
            kill_group();
            handle.reaped = true;
            handle.group_cleaned = true;
            return Ok(status);
        }
        if !handle.grace.is_zero() {
            if let Some(group) = &group {
                let _ = unsafe { libc::kill(-group.0, libc::SIGTERM) };
            }
            let deadline = Deadline::from(handle.grace.min(Duration::from_secs(3600)));
            while !bool::from(&deadline) {
                if let Some(status) = child.try_wait()? {
                    kill_group();
                    handle.reaped = true;
                    handle.group_cleaned = true;
                    return Ok(status);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        kill_group();
        let _ = child.kill();
        let status = child.wait()?;
        handle.reaped = true;
        handle.group_cleaned = true;
        Ok(status)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessAlive(pub bool);

impl From<i32> for ProcessAlive {
    fn from(pid: i32) -> Self {
        Self(pid > 0 && unsafe { libc::kill(pid as pid_t, 0) } == 0)
    }
}

pub struct ProcessGroup(pid_t);

impl TryFrom<u32> for ProcessGroup {
    type Error = io::Error;

    fn try_from(pid: u32) -> io::Result<Self> {
        let pid = pid_t::try_from(pid).map_err(|_| io::Error::other("invalid child PID"))?;
        if pid <= 1 {
            return Err(io::Error::other("invalid child PID"));
        }
        Ok(Self(pid))
    }
}

impl TryFrom<&ProcessGroup> for () {
    type Error = io::Error;

    fn try_from(group: &ProcessGroup) -> io::Result<Self> {
        if unsafe { libc::kill(-group.0, libc::SIGKILL) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(error)
    }
}
