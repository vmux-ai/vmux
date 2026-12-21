use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bevy_ecs::prelude::Component;
use vmux_job::Job;
use vmux_job::blocking::Lane;

use super::{
    CleanupData, Done, Flight, Guard, IoJob, IoValue, ProbeOutput, ProcessValue, Retained,
    ToolOutput,
};
use crate::environment::Environment;
use crate::execution::{Execution, Failure};
use crate::platform::{DxPlatform, Host};
use crate::signals::SignalDriver;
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

impl IoJob for ProbeProcess {
    type Data = ProbeOutput;
}

impl Job for ProbeProcess {
    type Output = Result<ProbeOutput, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut command = self.environment.command(self.program, &self.cwd);
        command.args(self.arguments);
        let output = Execution::new(command)
            .output_any(None)
            .map_err(Failure::from_error);
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        SignalDriver::check().map_err(Failure::from_error)?;
        Ok(ProbeOutput(output))
    }

    fn lane(&self) -> Lane {
        Lane::Process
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

impl IoJob for HashInput {
    type Data = ToolOutput;
}

impl Job for HashInput {
    type Output = Result<ToolOutput, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut command = self.environment.command("git", &self.cwd);
        command.args(["hash-object", "--stdin"]);
        let output = Execution::new(command)
            .output_any(Some(&self.bytes))
            .map_err(Failure::from_error)?;
        Ok(ToolOutput(output))
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[require(crate::debug::Io)]
pub struct AcquiredLock(pub Arc<TargetLock>);

impl IoValue for AcquiredLock {}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct AcquireTarget {
    pub root: PathBuf,
    pub target: PathBuf,
}

impl IoJob for AcquireTarget {
    type Data = AcquiredLock;
}

impl Job for AcquireTarget {
    type Output = Result<AcquiredLock, Failure>;

    fn run(self) -> Self::Output {
        let lease = TargetLock::acquire(&self.root, &self.target).map_err(Failure::from_error)?;
        Ok(AcquiredLock(Arc::new(lease)))
    }

    fn lane(&self) -> Lane {
        Lane::Process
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

impl CaptureOutput {
    pub fn new(
        environment: &Environment,
        cwd: &Path,
        program: OsString,
        arguments: Vec<OsString>,
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.to_owned(),
            program,
            arguments,
        }
    }
}

impl IoJob for CaptureOutput {
    type Data = ToolOutput;
}

impl Job for CaptureOutput {
    type Output = Result<ToolOutput, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut command = self.environment.command(self.program, &self.cwd);
        command.args(self.arguments);
        let output = Execution::new(command)
            .output_any(None)
            .map_err(Failure::from_error)?;
        Ok(ToolOutput(output))
    }

    fn lane(&self) -> Lane {
        Lane::Process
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

impl RunProcess {
    pub fn new(
        environment: &Environment,
        cwd: &Path,
        program: OsString,
        arguments: Vec<OsString>,
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.to_owned(),
            program,
            arguments,
        }
    }
}

impl IoJob for RunProcess {
    type Data = Done;
}

impl Job for RunProcess {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut command = self.environment.command(self.program, &self.cwd);
        command.args(self.arguments);
        Execution::new(command).run().map_err(Failure::from_error)?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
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
    retained: Option<Retained>,
}

impl SpawnProcess {
    pub fn new(
        environment: &Environment,
        cwd: &Path,
        program: OsString,
        arguments: Vec<OsString>,
    ) -> Self {
        Self {
            environment: environment.clone(),
            cwd: cwd.to_owned(),
            program,
            arguments,
            retained: None,
        }
    }
}

impl IoJob for SpawnProcess {
    type Data = ProcessValue;
    fn retain(&mut self, guard: &Arc<Guard>) {
        if let Some(route) = &guard.cleanup {
            self.retained = Some(Retained {
                target: guard.target.clone(),
                temporary: guard.temporary.clone(),
                io: Flight(guard.complete.clone()),
                route: route.clone(),
            });
        }
    }
}

impl Job for SpawnProcess {
    type Output = Result<ProcessValue, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut command = self.environment.command(self.program, &self.cwd);
        command.args(self.arguments);
        Host::configure_process_group(&mut command);
        let child = command
            .spawn()
            .map_err(|error| Failure::message(error.to_string()))?;
        if let Some(retained) = &self.retained {
            retained.route.flight.0.store(false, Ordering::Release);
        }
        Ok(ProcessValue {
            _lease: Arc::new(Process {
                child: Some(child),
                retained: self.retained,
            }),
        })
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

pub struct Process {
    child: Option<std::process::Child>,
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
            SignalDriver::terminate_group(child.id());
            let _ = child.wait();
        }
    }
}
