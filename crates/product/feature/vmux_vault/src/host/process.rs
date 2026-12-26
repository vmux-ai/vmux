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
pub(crate) struct ActiveVaultOperation;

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

impl ProcessOutcome {
    pub(crate) fn from_output(output: Output) -> Self {
        Self {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            exit_code: output.status.code(),
        }
    }

    pub(crate) fn text(self) -> Result<String, String> {
        if self.success {
            return Ok(self.stdout);
        }
        if !self.stderr.is_empty() {
            Err(self.stderr)
        } else if !self.stdout.is_empty() {
            Err(self.stdout)
        } else if let Some(code) = self.exit_code {
            Err(format!("command failed with exit status {code}"))
        } else {
            Err("command terminated by signal".to_string())
        }
    }

    pub(crate) fn is_remote_change_refusal(&self) -> bool {
        if self.success {
            return false;
        }
        let combined = format!("{}\n{}", self.stderr, self.stdout).to_ascii_lowercase();
        combined.contains("non-fast-forward")
            || combined.contains("fetch first")
            || combined.contains("cannot lock ref")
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
            let result = exec.run().map(ProcessOutcome::from_output);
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
            let result = exec.run().map(ProcessOutcome::from_output);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}
