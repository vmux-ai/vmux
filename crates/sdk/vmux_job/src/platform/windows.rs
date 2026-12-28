use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::{Duration, Instant};

use bounded::{BoundedFileReader, BoundedRunner};
use process_group::JobObjectGuard;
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
    job: Option<JobObjectGuard>,
    child: process_group::ChildHandle,
    grace: Duration,
}

impl OwnedProcessGroup {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        Self::new(command, Duration::from_millis(50))
    }

    pub(super) fn new(command: &mut Command, grace: Duration) -> io::Result<Self> {
        command.creation_flags(ISOLATED_CREATION_FLAGS);
        let job = JobObjectGuard::try_from(Win32JobLimits::default())?;
        let mut child = command.spawn()?;
        if let Err(error) = ProcessGroup::assign_child(&job, &child)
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
        let job = JobObjectGuard::try_from(Win32JobLimits::default())
            .ok()
            .filter(|guard| ProcessGroup::assign_child(guard, &child).is_ok());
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
            let _ = ProcessGroup::terminate_job(job, io.exit_code);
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
        BoundedRunner::try_from((command, process.options))?.run(is_canceled)
    }

    pub fn read_regular_file(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
        BoundedFileReader::new(Win32BoundedReadSpec::regular(max_bytes)).read(path)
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
