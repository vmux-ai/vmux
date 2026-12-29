use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use bounded::BoundedRunner;
#[cfg(target_os = "linux")]
use libc::c_uint;
pub use process_group::ProcessGroup;

use crate::handle::{BoundedProcessOptions, ProcessError};

mod bounded;
mod process_group;
#[cfg(test)]
mod tests;

pub struct Descriptors {
    fallback_limit: i32,
}

impl Descriptors {
    pub fn isolate(command: &mut Command) -> io::Result<()> {
        let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let spec = Self {
            fallback_limit: if limit < 0 {
                65_536
            } else {
                limit.min(65_536) as i32
            },
        };
        let fallback_limit = spec.fallback_limit;
        unsafe {
            command.pre_exec(move || {
                #[cfg(target_os = "linux")]
                {
                    const CLOSE_RANGE_CLOEXEC: c_uint = 1 << 2;
                    if libc::syscall(
                        libc::SYS_close_range,
                        3 as c_uint,
                        c_uint::MAX,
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

#[derive(Debug)]
pub struct BoundedOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl From<BoundedOutput> for Output {
    fn from(output: BoundedOutput) -> Self {
        Self {
            status: output.status,
            stdout: output.stdout,
            stderr: output.stderr,
        }
    }
}

impl BoundedOutput {
    pub fn into_std_output(self) -> Output {
        self.into()
    }
}

pub struct OwnedProcessGroup {
    child: process_group::ChildHandle,
}

impl OwnedProcessGroup {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        Self::new(command, Duration::from_millis(50))
    }

    pub(super) fn new(command: &mut Command, grace: Duration) -> io::Result<Self> {
        command.process_group(0);
        let child = command.spawn()?;
        Ok(Self {
            child: process_group::ChildHandle {
                child: Some(child),
                reaped: false,
                group_cleaned: false,
                grace,
            },
        })
    }
}

impl From<Child> for OwnedProcessGroup {
    fn from(child: Child) -> Self {
        Self {
            child: process_group::ChildHandle {
                child: Some(child),
                reaped: false,
                group_cleaned: false,
                grace: Duration::from_millis(50),
            },
        }
    }
}

pub struct OwnedProcessGroupIo {
    reap_group: bool,
}

impl OwnedProcessGroupIo {
    pub fn child_mut(group: &mut OwnedProcessGroup) -> &mut Child {
        group.child.child.as_mut().expect("owned child taken")
    }

    pub fn kill_and_reap(group: &mut OwnedProcessGroup) {
        let io = Self { reap_group: true };
        if io.reap_group {
            ProcessGroup::reap_handle(&mut group.child);
        }
    }
}

pub struct BoundedProcess {
    options: BoundedProcessOptions,
}

impl BoundedProcess {
    pub fn run_output(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Result<BoundedOutput, ProcessError> {
        Self::run(
            command,
            BoundedProcessOptions::new(timeout, max_output_bytes),
            || false,
        )
    }

    pub fn run(
        command: Command,
        options: BoundedProcessOptions,
        is_canceled: impl Fn() -> bool,
    ) -> Result<BoundedOutput, ProcessError> {
        if is_canceled() {
            return Err(ProcessError::Canceled);
        }
        let process = Self { options };
        BoundedRunner::try_from((command, process.options))?.run(is_canceled)
    }
}

pub(super) struct Deadline(Option<Instant>);

impl Deadline {
    pub(super) fn after(duration: Duration) -> Self {
        Self(Instant::now().checked_add(duration))
    }

    pub(super) fn reached(&self) -> bool {
        self.0.is_some_and(|limit| Instant::now() >= limit)
    }

    pub(super) fn remaining(&self, cap: Duration) -> Duration {
        self.0.map_or(cap, |limit| {
            limit.saturating_duration_since(Instant::now()).min(cap)
        })
    }
}
