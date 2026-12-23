use std::path::PathBuf;
use std::process::{Command, Output};
use std::task::Waker;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{JobWake, TaskPoll};

use super::VaultOperationOutput;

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
pub(crate) struct VaultTasks<'w> {
    job_wake: Option<Res<'w, JobWake>>,
}

impl VaultTasks<'_> {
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
        let wake = wake.0.clone();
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
pub(crate) struct GitProcesses<'w> {
    pub(crate) tasks: VaultTasks<'w>,
}

impl GitProcesses<'_> {
    pub(crate) fn spawn(
        &self,
        wake: &VaultWake,
        directory: PathBuf,
        args: Vec<String>,
    ) -> GitProcessTask {
        GitProcessTask(self.tasks.spawn(wake, move || {
            let mut command = Command::new("git");
            command.current_dir(&directory);
            vmux_job::process::GitEnv::scrub(&mut command);
            command.args([
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "protocol.fd.allow=never",
            ]);
            if let Some(executable) =
                vmux_path::Executable::find("gh").map(vmux_path::Executable::into_path)
            {
                let config_dir = vmux_profile::ProfilePaths::current()
                    .application_data()
                    .join("auth/github");
                let quoted = format!("'{}'", executable.to_string_lossy().replace('\'', "'\\''"));
                let helper =
                    format!("credential.https://github.com.helper=!{quoted} auth git-credential");
                command
                    .args(["-c", "credential.https://github.com.helper=", "-c", &helper])
                    .env("GH_CONFIG_DIR", &config_dir);
                for variable in GH_SCRUB_VARS {
                    command.env_remove(variable);
                }
            }
            let output = command
                .args(&args)
                .output()
                .map_err(|error| format!("failed to run git: {error}"))?;
            Ok(ProcessOutcome::from_output(output))
        }))
    }

    pub(crate) fn spawn_global(&self, wake: &VaultWake, args: Vec<String>) -> GitProcessTask {
        GitProcessTask(self.tasks.spawn(wake, move || {
            let mut command = Command::new("git");
            vmux_job::process::GitEnv::scrub(&mut command);
            let output = command
                .args([
                    "-c",
                    "protocol.ext.allow=never",
                    "-c",
                    "protocol.fd.allow=never",
                ])
                .args(&args)
                .output()
                .map_err(|error| format!("failed to run git: {error}"))?;
            Ok(ProcessOutcome::from_output(output))
        }))
    }

    pub(crate) fn spawn_gh(
        &self,
        wake: &VaultWake,
        directory: Option<PathBuf>,
        args: Vec<String>,
    ) -> GitProcessTask {
        GitProcessTask(self.tasks.spawn(wake, move || {
            let executable = vmux_path::Executable::find("gh")
                .map(vmux_path::Executable::into_path)
                .ok_or_else(|| "GitHub CLI is not installed".to_string())?;
            let config_dir = vmux_profile::ProfilePaths::current()
                .application_data()
                .join("auth/github");
            std::fs::create_dir_all(&config_dir)
                .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
            let mut command = Command::new(executable);
            for variable in GH_SCRUB_VARS {
                command.env_remove(variable);
            }
            command
                .env("GH_CONFIG_DIR", config_dir)
                .env("GH_NO_UPDATE_NOTIFIER", "1");
            if let Some(directory) = directory {
                command.current_dir(directory);
            }
            let output = command
                .args(&args)
                .output()
                .map_err(|error| format!("failed to run gh: {error}"))?;
            Ok(ProcessOutcome::from_output(output))
        }))
    }
}
