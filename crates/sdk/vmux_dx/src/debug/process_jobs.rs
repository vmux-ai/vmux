use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use super::jobs::{CleanupData, Guard, Payload, Retained};
use crate::environment::{CommandSpec, Environment};
use crate::execution::{Execution, Failure};
use crate::target_lock::TargetLock;

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct ProbeProcess {
    pub environment: Environment,
    pub cwd: PathBuf,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

impl TryFrom<(ProbeProcess, CancelToken, Arc<Guard>)> for Payload<Result<Output, Failure>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (ProbeProcess, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        let mut command = Command::from(CommandSpec(&job.environment, job.program, &job.cwd));
        command.args(job.arguments);
        let output =
            Output::try_from(Execution::from((command, &cancel, false))).map_err(Failure::from);
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        crate::platform::SignalChecked::try_from(())
            .map(|value| value.0)
            .map_err(Failure::from)?;
        Ok(Self(output))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct HashInput {
    pub environment: Environment,
    pub cwd: PathBuf,
    pub bytes: Vec<u8>,
}

impl TryFrom<(HashInput, CancelToken, Arc<Guard>)> for Payload<Output> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (HashInput, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        let mut command = Command::from(CommandSpec(&job.environment, "git", &job.cwd));
        command.args(["hash-object", "--stdin"]);
        Output::try_from(Execution::from((command, &cancel, Some(&job.bytes), false)))
            .map(Self)
            .map_err(Failure::from)
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct AcquiredLock(pub Arc<TargetLock>);

impl From<Arc<TargetLock>> for AcquiredLock {
    fn from(value: Arc<TargetLock>) -> Self {
        Self(value)
    }
}

impl TryFrom<(Arc<TargetLock>, bool)> for AcquiredLock {
    type Error = Failure;

    fn try_from((value, _optional): (Arc<TargetLock>, bool)) -> Result<Self, Failure> {
        Ok(Self(value))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct AcquireTarget {
    pub root: PathBuf,
    pub target: PathBuf,
}

impl TryFrom<(AcquireTarget, CancelToken, Arc<Guard>)> for Payload<Arc<TargetLock>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (AcquireTarget, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        let lease =
            TargetLock::try_from((&job.root, &job.target, &cancel)).map_err(Failure::from)?;
        Ok(Self(Arc::new(lease)))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CaptureOutput {
    pub environment: Environment,
    pub cwd: PathBuf,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

impl<P: AsRef<Path>> From<(&Environment, P, OsString, Vec<OsString>)> for CaptureOutput {
    fn from(
        (environment, cwd, program, arguments): (&Environment, P, OsString, Vec<OsString>),
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.as_ref().to_owned(),
            program,
            arguments,
        }
    }
}

impl TryFrom<(CaptureOutput, CancelToken, Arc<Guard>)> for Payload<Output> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (CaptureOutput, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        let mut command = Command::from(CommandSpec(&job.environment, job.program, &job.cwd));
        command.args(job.arguments);
        Output::try_from(Execution::from((command, &cancel, false)))
            .map(Self)
            .map_err(Failure::from)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct RunProcess {
    pub environment: Environment,
    pub cwd: PathBuf,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

impl From<(&Environment, &Path, OsString, Vec<OsString>)> for RunProcess {
    fn from(
        (environment, cwd, program, arguments): (&Environment, &Path, OsString, Vec<OsString>),
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.to_owned(),
            program,
            arguments,
        }
    }
}

impl TryFrom<(RunProcess, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (RunProcess, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        let mut command = Command::from(CommandSpec(&job.environment, job.program, &job.cwd));
        command.args(job.arguments);
        <()>::try_from(Execution::from((command, &cancel)))
            .map(Self)
            .map_err(Failure::from)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct SpawnProcess {
    pub environment: Environment,
    pub cwd: PathBuf,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

impl<P: AsRef<Path>> From<(&Environment, P, OsString, Vec<OsString>)> for SpawnProcess {
    fn from(
        (environment, cwd, program, arguments): (&Environment, P, OsString, Vec<OsString>),
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.as_ref().to_owned(),
            program,
            arguments,
        }
    }
}

impl TryFrom<(SpawnProcess, CancelToken, Arc<Guard>)> for Payload<Arc<Process>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, guard): (SpawnProcess, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if bool::from(&cancel) {
            return Err(Failure::from("Debug IO canceled"));
        }
        let retained = guard.cleanup.as_ref().map(|route| Retained {
            target: guard.target.clone(),
            temporary: guard.temporary.clone(),
            io: guard.complete.clone(),
            route: route.clone(),
        });
        let mut command = Command::from(CommandSpec(&job.environment, job.program, &job.cwd));
        command.args(job.arguments);
        let _ = crate::platform::ProcessGroupConfigured::from(&mut command);
        let child = command
            .spawn()
            .map_err(|error| Failure::from(error.to_string()))?;
        if let Some(retained) = &retained {
            retained.route.flight.store(false, Ordering::Release);
        }
        Ok(Self(Arc::new(Process {
            child: Some(child),
            retained,
        })))
    }
}

pub struct Process {
    child: Option<Child>,
    retained: Option<Retained>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if let Some(retained) = self.retained.take() {
            let entity = retained.route.entity;
            let sender = retained.route.sender.clone();
            let wake = retained.route.wake.clone();
            let data = CleanupData {
                child: Some(child),
                retained,
            };
            if let Err(error) = sender.send((entity, data)) {
                drop(error);
            } else {
                wake.wake_by_ref();
            }
        } else {
            let _ = crate::platform::SignalGroupTerminated::from(child.id());
            let _ = child.wait();
        }
    }
}
