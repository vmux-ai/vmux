use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use bounded::{BoundedFileReader, BoundedRunner};
use process_group::ObjectGuard;
pub use process_group::ProcessGroup;

use crate::handle::{BoundedProcessOptions, ProcessError};
use crate::platform::win32_spec::{
    ISOLATED_CREATION_FLAGS, JOB_TERMINATION_EXIT_CODE, Win32BoundedReadSpec, Win32CommandFlags,
    Win32JobLimits,
};

mod bounded;
mod process_group;

pub struct Descriptors {
    creation_flags: u32,
}

impl Descriptors {
    pub fn isolate(command: &mut Command) -> io::Result<()> {
        let spec = Self {
            creation_flags: u32::from(Win32CommandFlags::default()),
        };
        command.creation_flags(spec.creation_flags);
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

pub struct OwnedProcessGroup {
    job: Option<ObjectGuard>,
    child: process_group::ChildHandle,
    grace: Duration,
}

impl OwnedProcessGroup {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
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
            },
            grace,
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
            },
            grace: Duration::from_millis(50),
        }
    }
}

pub struct OwnedProcessGroupIo {
    exit_code: u32,
}

impl OwnedProcessGroupIo {
    pub fn child_mut(group: &mut OwnedProcessGroup) -> &mut Child {
        group
            .child
            .child
            .as_mut()
            .expect("owned child already taken")
    }

    pub fn kill_and_reap(group: &mut OwnedProcessGroup) {
        let io = Self {
            exit_code: JOB_TERMINATION_EXIT_CODE,
        };
        if let Some(job) = group.job.as_ref() {
            let _ = ProcessGroup::try_from((job, io.exit_code));
        }
        group.job = None;
        if let Some(child) = group.child.child.as_mut()
            && ProcessGroup::terminate_then_kill(child, group.grace).is_ok()
        {
            group.child.reaped = true;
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
        BoundedOutput::try_from((
            BoundedRunner::try_from((command, process.options))?,
            is_canceled,
        ))
    }

    pub fn read_regular_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
        BoundedFileReader::try_from((Win32BoundedReadSpec::from(max_bytes), path))
            .map(|reader| reader.bytes)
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
