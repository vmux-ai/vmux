use std::path::PathBuf;
use std::process::{Command, Output};
use std::task::Waker;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{JobWake, TaskPoll};

use super::VaultOperationOutput;

const GIT_PROTO_ARGS: [&str; 4] = [
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
];

const GH_SCRUB_VARS: [&str; 7] = [
    "GH_CONFIG_DIR",
    "GH_ENTERPRISE_TOKEN",
    "GH_HOST",
    "GH_PROMPT_DISABLED",
    "GH_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITHUB_TOKEN",
];

#[derive(Component, Clone)]
pub(crate) struct RepoClaim {
    pub(crate) root: PathBuf,
    pub(crate) repository: PathBuf,
}

#[derive(Component, Clone)]
pub(crate) struct VaultWake(pub(crate) Option<Waker>);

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

#[derive(SystemParam)]
pub(crate) struct VaultTasks<'w, 's> {
    pub(crate) commands: Commands<'w, 's>,
    job_wake: Option<Res<'w, JobWake>>,
}

impl VaultTasks<'_, '_> {
    pub(crate) fn wake(&self) -> VaultWake {
        VaultWake(
            self.job_wake
                .as_deref()
                .map(|wake: &JobWake| wake.0.clone()),
        )
    }

    pub(crate) fn notify(&self, wake: &VaultWake) {
        if let Some(wake) = &wake.0 {
            wake.wake_by_ref();
        }
    }

    pub(crate) fn spawn<T: Send + 'static>(
        &self,
        wake: &VaultWake,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Task<T> {
        let wake = wake
            .0
            .clone()
            .or_else(|| self.job_wake.as_deref().map(|w| w.0.clone()));
        IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })
    }

    pub(crate) fn poll<T>(&self, task: &mut Task<T>) -> Option<T> {
        TaskPoll(self.job_wake.as_deref()).poll(task)
    }
}

#[derive(SystemParam)]
pub(crate) struct GitProcesses<'w, 's> {
    pub(crate) commands: Commands<'w, 's>,
    job_wake: Option<Res<'w, JobWake>>,
}

impl GitProcesses<'_, '_> {
    pub(crate) fn notify(&self, wake: &VaultWake) {
        if let Some(wake) = wake.0.as_ref().or(self.job_wake.as_deref().map(|w| &w.0)) {
            wake.wake_by_ref();
        }
    }

    fn spawn_task(
        &self,
        wake: &VaultWake,
        work: impl FnOnce() -> Result<ProcessOutcome, String> + Send + 'static,
    ) -> GitProcessTask {
        let wake = wake
            .0
            .clone()
            .or_else(|| self.job_wake.as_deref().map(|w| w.0.clone()));
        GitProcessTask(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }

    pub(crate) fn spawn(
        &self,
        wake: &VaultWake,
        dir: PathBuf,
        args: Vec<String>,
    ) -> GitProcessTask {
        self.spawn_git(wake, Some(dir), args)
    }

    pub(crate) fn spawn_global(&self, wake: &VaultWake, args: Vec<String>) -> GitProcessTask {
        self.spawn_git(wake, None, args)
    }

    fn spawn_git(
        &self,
        wake: &VaultWake,
        dir: Option<PathBuf>,
        args: Vec<String>,
    ) -> GitProcessTask {
        self.spawn_task(wake, move || {
            let mut cmd = Command::new("git");
            vmux_job::process::GitEnv::scrub(&mut cmd);
            cmd.args(GIT_PROTO_ARGS);
            if let Some(dir) = dir {
                cmd.current_dir(dir);
                if let Some(exe) = vmux_path::Executable::find("gh") {
                    let cfg = vmux_profile::ProfilePaths::current()
                        .application_data()
                        .join("auth/github");
                    let q = exe.into_path().to_string_lossy().replace('\'', "'\\''");
                    let h = format!(
                        "credential.https://github.com.helper=!'{}' auth git-credential",
                        q
                    );
                    cmd.args(["-c", "credential.https://github.com.helper=", "-c", &h])
                        .env("GH_CONFIG_DIR", cfg);
                    for v in GH_SCRUB_VARS {
                        cmd.env_remove(v);
                    }
                }
            }
            let out = cmd
                .args(&args)
                .output()
                .map_err(|e| format!("failed to run git: {e}"))?;
            Ok(ProcessOutcome::from_output(out))
        })
    }

    pub(crate) fn spawn_gh(
        &self,
        wake: &VaultWake,
        dir: Option<PathBuf>,
        args: Vec<String>,
    ) -> GitProcessTask {
        self.spawn_task(wake, move || {
            let exe = vmux_path::Executable::find("gh")
                .ok_or_else(|| "GitHub CLI is not installed".to_string())?
                .into_path();
            let cfg = vmux_profile::ProfilePaths::current()
                .application_data()
                .join("auth/github");
            std::fs::create_dir_all(&cfg)
                .map_err(|e| format!("failed to create GitHub config directory: {e}"))?;
            let mut cmd = Command::new(exe);
            for v in GH_SCRUB_VARS {
                cmd.env_remove(v);
            }
            cmd.env("GH_CONFIG_DIR", cfg)
                .env("GH_NO_UPDATE_NOTIFIER", "1");
            if let Some(dir) = dir {
                cmd.current_dir(dir);
            }
            let out = cmd
                .args(&args)
                .output()
                .map_err(|e| format!("failed to run gh: {e}"))?;
            Ok(ProcessOutcome::from_output(out))
        })
    }
}
