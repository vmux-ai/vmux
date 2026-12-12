use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use bevy_tasks::{IoTaskPool, TaskPool};

pub struct Descriptors;

impl Descriptors {
    pub fn isolate(command: &mut Command) -> io::Result<()> {
        let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let fallback_limit = if limit < 0 {
            65_536
        } else {
            limit.min(65_536) as i32
        };
        unsafe {
            command.pre_exec(move || {
                #[cfg(target_os = "linux")]
                {
                    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
                    if libc::syscall(
                        libc::SYS_close_range,
                        3 as libc::c_uint,
                        libc::c_uint::MAX,
                        CLOSE_RANGE_CLOEXEC,
                    ) == 0
                    {
                        return Ok(());
                    }
                }
                for descriptor in 3..fallback_limit {
                    let flags = libc::fcntl(descriptor, libc::F_GETFD);
                    if flags >= 0
                        && libc::fcntl(descriptor, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok(())
    }
}

pub struct ProcessGroup(libc::pid_t);

pub struct Reaper;

impl Reaper {
    pub fn start(mut child: Child) -> io::Result<()> {
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let _ = child.wait();
            })
            .detach();
        Ok(())
    }
}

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

    pub fn terminate_then_kill(child: &mut Child, grace: Duration) -> io::Result<ExitStatus> {
        let group = Self::of(child.id()).ok();
        if let Some(status) = child.try_wait()? {
            if let Some(group) = &group {
                let _ = group.kill();
            }
            return Ok(status);
        }
        if !grace.is_zero() {
            if let Some(group) = &group {
                let _ = group.terminate();
            }
            let bounded = grace.min(Duration::from_secs(3600));
            let deadline = Instant::now().checked_add(bounded);
            while deadline.is_some_and(|limit| Instant::now() < limit) {
                if let Some(status) = child.try_wait()? {
                    if let Some(group) = &group {
                        let _ = group.kill();
                    }
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if let Some(group) = &group {
            let _ = group.kill();
        }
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

pub struct OwnedProcessGroup {
    child: Option<Child>,
    reaped: bool,
    grace: Duration,
}

impl OwnedProcessGroup {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        command.process_group(0);
        let child = command.spawn()?;
        Ok(Self::from_child(child))
    }

    pub fn from_child(child: Child) -> Self {
        Self {
            child: Some(child),
            reaped: false,
            grace: Duration::from_millis(50),
        }
    }

    pub fn with_grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }

    pub fn id(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    pub fn kill_group(&self) {
        if let Some(child) = &self.child {
            ProcessGroup::kill_pid(child.id());
        }
    }

    pub fn into_reaper(mut self) -> io::Result<()> {
        self.reaped = true;
        match self.child.take() {
            Some(child) => Reaper::start(child),
            None => Ok(()),
        }
    }
}

pub struct OwnedProcessGroupIo;

impl OwnedProcessGroupIo {
    pub fn child_mut(group: &mut OwnedProcessGroup) -> &mut Child {
        group.child.as_mut().expect("owned child already taken")
    }

    pub fn try_wait(group: &mut OwnedProcessGroup) -> io::Result<Option<ExitStatus>> {
        if group.reaped {
            return Ok(None);
        }
        let Some(child) = group.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            group.reaped = true;
        }
        Ok(status)
    }

    pub fn wait(group: &mut OwnedProcessGroup) -> io::Result<ExitStatus> {
        let status = Self::child_mut(group).wait()?;
        group.reaped = true;
        Ok(status)
    }

    pub fn terminate_then_kill(
        group: &mut OwnedProcessGroup,
        grace: Duration,
    ) -> io::Result<ExitStatus> {
        let status = ProcessGroup::terminate_then_kill(Self::child_mut(group), grace)?;
        group.reaped = true;
        Ok(status)
    }

    pub fn kill_and_reap(group: &mut OwnedProcessGroup) {
        if group.child.is_some() {
            let _ = Self::terminate_then_kill(group, group.grace);
        }
    }
}

impl Drop for OwnedProcessGroup {
    fn drop(&mut self) {
        if !self.reaped {
            OwnedProcessGroupIo::kill_and_reap(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    #[test]
    fn isolated_child_cannot_access_a_parent_descriptor_that_would_otherwise_be_inherited() {
        let file = tempfile::tempfile().unwrap();
        let descriptor = file.as_raw_fd();
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFD) };
        assert!(flags >= 0);
        assert_eq!(
            unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags & !libc::FD_CLOEXEC) },
            0
        );
        let path = format!("/dev/fd/{descriptor}");
        assert!(
            Command::new("/bin/test")
                .args(["-e", &path])
                .status()
                .unwrap()
                .success()
        );
        let mut child = Command::new("/bin/test");
        child.args(["-e", &path]);
        Descriptors::isolate(&mut child).unwrap();
        assert!(!child.status().unwrap().success());
    }

    #[test]
    fn exited_child_is_reaped_instead_of_remaining_a_zombie() {
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id() as libc::pid_t;
        Reaper::start(child).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while ProcessGroup::alive(pid) {
            assert!(Instant::now() < deadline, "child was not reaped");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!ProcessGroup::alive(pid));
    }

    #[test]
    fn isolated_spawn_still_reports_an_executable_that_does_not_exist() {
        let directory = tempfile::tempdir().unwrap();
        let mut command = Command::new(directory.path().join("missing"));
        Descriptors::isolate(&mut command).unwrap();
        assert_eq!(command.spawn().unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn process_group_rejects_pid_zero_and_one() {
        assert!(ProcessGroup::of(0).is_err());
        assert!(ProcessGroup::of(1).is_err());
        assert!(!ProcessGroup::alive(0));
        assert!(!ProcessGroup::alive(-1));
        assert!(ProcessGroup::alive(std::process::id() as i32));
    }

    #[test]
    fn owned_process_group_drop_terminates_and_reaps_descendants() {
        let directory = tempfile::tempdir().unwrap();
        let child_pid_file = directory.path().join("child.pid");
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "sleep 60 & echo $! > \"$1\"; wait",
            "spawn-test",
            child_pid_file.to_str().unwrap(),
        ]);
        let group = OwnedProcessGroup::spawn(&mut command)
            .unwrap()
            .with_grace(Duration::from_millis(20));
        let leader = group.id() as i32;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !child_pid_file.exists() {
            assert!(Instant::now() < deadline, "grandchild pid not written");
            std::thread::sleep(Duration::from_millis(5));
        }
        let descendant = std::fs::read_to_string(&child_pid_file)
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        assert!(ProcessGroup::alive(leader));
        assert!(ProcessGroup::alive(descendant));

        drop(group);

        let reap_deadline = Instant::now() + Duration::from_secs(2);
        while ProcessGroup::alive(leader) || ProcessGroup::alive(descendant) {
            assert!(Instant::now() < reap_deadline, "group survived drop");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn terminate_then_kill_handles_duration_max_grace_without_overflow() {
        let mut command = Command::new("/bin/sleep");
        command.arg("10");
        let mut group = OwnedProcessGroup::spawn(&mut command).unwrap();
        let child = group.child.as_mut().unwrap();
        let status = ProcessGroup::terminate_then_kill(child, Duration::MAX).unwrap();
        assert!(!status.success());
    }
}
