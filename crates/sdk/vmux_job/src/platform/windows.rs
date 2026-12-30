use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use bounded::BoundedRunner;
use process_group::ObjectGuard;
pub use process_group::{ProcessAlive, ProcessGroup};

use crate::handle::{BoundedProcessOptions, ProcessError};
use crate::platform::win32_spec::{
    ISOLATED_CREATION_FLAGS, JOB_TERMINATION_EXIT_CODE, Win32CommandFlags, Win32JobLimits,
};

mod bounded;
mod process_group;

pub struct Descriptors {
    creation_flags: u32,
}

impl TryFrom<&mut Command> for Descriptors {
    type Error = io::Error;

    fn try_from(command: &mut Command) -> io::Result<Self> {
        let spec = Self {
            creation_flags: u32::from(Win32CommandFlags::default()),
        };
        command.creation_flags(spec.creation_flags);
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
    job: Option<ObjectGuard>,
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
        command.creation_flags(ISOLATED_CREATION_FLAGS);
        let job = ObjectGuard::try_from(Win32JobLimits::default())?;
        let mut child = command.spawn()?;
        if let Err(error) = ProcessGroup::try_from((&job, &child))
            && child.try_wait()?.is_none()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(Self {
            job: Some(job),
            child: process_group::ChildHandle {
                child: Some(child),
                reaped: false,
                grace,
            },
        })
    }
}

impl From<Child> for OwnedProcessGroup {
    fn from(child: Child) -> Self {
        let job = ObjectGuard::try_from(Win32JobLimits::default())
            .ok()
            .filter(|guard| ProcessGroup::try_from((guard, &child)).is_ok());
        Self {
            job,
            child: process_group::ChildHandle {
                child: Some(child),
                reaped: false,
                grace: Duration::from_millis(50),
            },
        }
    }
}

impl AsMut<Child> for OwnedProcessGroup {
    fn as_mut(&mut self) -> &mut Child {
        self.child
            .child
            .as_mut()
            .expect("owned child already taken")
    }
}

pub struct OwnedProcessGroupIo {
    exit_code: u32,
}

impl From<&mut OwnedProcessGroup> for OwnedProcessGroupIo {
    fn from(group: &mut OwnedProcessGroup) -> Self {
        let io = Self {
            exit_code: JOB_TERMINATION_EXIT_CODE,
        };
        if let Some(job) = group.job.as_ref() {
            let _ = ProcessGroup::try_from((job, io.exit_code));
        }
        group.job = None;
        if ExitStatus::try_from(&mut group.child).is_ok() {
            group.child.reaped = true;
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
