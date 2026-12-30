use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use bounded::BoundedRunner;
#[cfg(target_os = "linux")]
use libc::c_uint;
pub use process_group::{ProcessAlive, ProcessGroup};

use crate::handle::{BoundedProcessOptions, ProcessError};

mod bounded;
mod process_group;
#[cfg(test)]
mod tests;

pub struct Descriptors {
    fallback_limit: i32,
}

impl TryFrom<&mut Command> for Descriptors {
    type Error = io::Error;

    fn try_from(command: &mut Command) -> io::Result<Self> {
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
        Ok(spec)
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

pub struct OwnedProcessGroup {
    child: process_group::ChildHandle,
}

impl TryFrom<&mut Command> for OwnedProcessGroup {
    type Error = io::Error;

    fn try_from(command: &mut Command) -> io::Result<Self> {
        Self::try_from((command, Duration::from_millis(50)))
    }
}

impl TryFrom<(&mut Command, Duration)> for OwnedProcessGroup {
    type Error = io::Error;

    fn try_from((command, grace): (&mut Command, Duration)) -> io::Result<Self> {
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

impl AsMut<Child> for OwnedProcessGroup {
    fn as_mut(&mut self) -> &mut Child {
        self.child.child.as_mut().expect("owned child taken")
    }
}

pub struct OwnedProcessGroupIo {
    reap_group: bool,
}

impl From<&mut OwnedProcessGroup> for OwnedProcessGroupIo {
    fn from(group: &mut OwnedProcessGroup) -> Self {
        let io = Self { reap_group: true };
        if io.reap_group {
            let _ = bool::from(&mut group.child);
        }
        io
    }
}

#[derive(Debug)]
pub struct BoundedProcess(pub BoundedOutput);

impl TryFrom<(Command, Duration, usize)> for BoundedProcess {
    type Error = ProcessError;

    fn try_from(
        (command, timeout, max_output_bytes): (Command, Duration, usize),
    ) -> Result<Self, Self::Error> {
        Self::try_from((
            command,
            BoundedProcessOptions::from((timeout, max_output_bytes)),
            || false,
        ))
    }
}

impl<F: Fn() -> bool> TryFrom<(Command, BoundedProcessOptions, F)> for BoundedProcess {
    type Error = ProcessError;

    fn try_from(
        (command, options, is_canceled): (Command, BoundedProcessOptions, F),
    ) -> Result<Self, Self::Error> {
        if is_canceled() {
            return Err(ProcessError::Canceled);
        }
        BoundedOutput::try_from((BoundedRunner::try_from((command, options))?, is_canceled))
            .map(Self)
    }
}

pub(super) struct Deadline(Option<Instant>);

impl From<Duration> for Deadline {
    fn from(duration: Duration) -> Self {
        Self(Instant::now().checked_add(duration))
    }
}

impl From<&Deadline> for bool {
    fn from(deadline: &Deadline) -> Self {
        deadline.0.is_some_and(|limit| Instant::now() >= limit)
    }
}

impl From<&Deadline> for Option<Duration> {
    fn from(deadline: &Deadline) -> Self {
        deadline
            .0
            .map(|limit| limit.saturating_duration_since(Instant::now()))
    }
}
