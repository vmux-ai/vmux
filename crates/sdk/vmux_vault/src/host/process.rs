use std::path::PathBuf;
use std::process::Output;
use std::task::Waker;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::JobWake;

use super::VaultOperationOutput;
use crate::storage::{VaultGhExec, VaultGitExec};

#[derive(Component, Clone)]
pub(crate) struct RepoClaim {
    pub(crate) root: PathBuf,
    pub(crate) repository: PathBuf,
}

#[derive(Component, Clone)]
pub(crate) struct VaultWake(pub(crate) Option<Waker>);

#[derive(QueryData)]
pub(super) struct VaultStorageWake {
    pub(super) entity: Entity,
    pub(super) storage: &'static super::key::AcceptedStorage,
    pub(super) wake: &'static VaultWake,
}

#[derive(Component)]
pub(crate) struct VaultOperationOutcome(pub(crate) Result<VaultOperationOutput, String>);

#[derive(Component)]
pub(crate) struct GitProcessTask(pub(crate) Task<Result<ProcessOutcome, String>>);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProcessOutcome {
    pub(crate) success: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) exit_code: Option<i32>,
}

impl From<Output> for ProcessOutcome {
    fn from(output: Output) -> Self {
        Self {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            exit_code: output.status.code(),
        }
    }
}

impl TryFrom<ProcessOutcome> for String {
    type Error = String;

    fn try_from(outcome: ProcessOutcome) -> Result<Self, String> {
        if outcome.success {
            return Ok(outcome.stdout);
        }
        if !outcome.stderr.is_empty() {
            Err(outcome.stderr)
        } else if !outcome.stdout.is_empty() {
            Err(outcome.stdout)
        } else if let Some(code) = outcome.exit_code {
            Err(format!("command failed with exit status {code}"))
        } else {
            Err("command terminated by signal".to_string())
        }
    }
}

impl From<Option<&JobWake>> for VaultWake {
    fn from(job_wake: Option<&JobWake>) -> Self {
        Self(job_wake.map(|wake| wake.0.clone()))
    }
}

impl From<(&VaultWake, Option<&JobWake>, VaultGitExec)> for GitProcessTask {
    fn from((wake, job_wake, exec): (&VaultWake, Option<&JobWake>, VaultGitExec)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = Output::try_from(exec).map(ProcessOutcome::from);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

impl From<(&VaultWake, Option<&JobWake>, VaultGhExec)> for GitProcessTask {
    fn from((wake, job_wake, exec): (&VaultWake, Option<&JobWake>, VaultGhExec)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = Output::try_from(exec).map(ProcessOutcome::from);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}
