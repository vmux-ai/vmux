use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::task::Waker;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use vmux_ecs::JobWake;

use crate::host::VaultOperationOutput;

#[derive(Component, Clone)]
pub(crate) struct RepoClaim {
    pub(crate) root: PathBuf,
    pub(crate) repository: PathBuf,
}

pub(crate) struct RepoClaimCheck<'a>(pub(crate) &'a RepoClaim);

impl RepoClaimCheck<'_> {
    pub(crate) fn conflicts(&self, other: &RepoClaim) -> bool {
        self.0.root == other.root || self.0.repository == other.repository
    }
}

#[derive(Component, Clone)]
pub(crate) struct VaultWake(pub(crate) Option<Waker>);

impl VaultWake {
    pub(crate) fn from_wake(wake: Option<&JobWake>) -> Self {
        Self(vmux_ecs::JobWakeOps::optional_waker(wake))
    }
}

pub(crate) struct VaultWakeHandle<'a>(pub(crate) &'a VaultWake);

impl VaultWakeHandle<'_> {
    pub(crate) fn notify(&self) {
        if let Some(wake) = &self.0.0 {
            wake.wake_by_ref();
        }
    }

    pub(crate) fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Task<T> {
        let wake = self.0.0.clone();
        IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            result
        })
    }
}

#[derive(Component)]
pub(crate) struct ActiveVaultOperation;

#[derive(Component)]
pub(crate) struct VaultOperationOutcome(pub(crate) Result<VaultOperationOutput, String>);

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

#[derive(Component)]
pub(crate) struct GitProcessTask(pub(crate) Task<Result<ProcessOutcome, String>>);

struct GitProcessIo;

impl GitProcessIo {
    fn run_gh(directory: Option<PathBuf>, args: Vec<String>) -> Result<ProcessOutcome, String> {
        let executable = vmux_path::Executable::find("gh")
            .map(vmux_path::Executable::into_path)
            .ok_or_else(|| "GitHub CLI is not installed".to_string())?;
        let config_dir = vmux_profile::ProfilePaths::current()
            .application_data()
            .join("auth/github");
        std::fs::create_dir_all(&config_dir)
            .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
        let mut command = Command::new(executable);
        for variable in [
            "GH_CONFIG_DIR",
            "GH_ENTERPRISE_TOKEN",
            "GH_HOST",
            "GH_PROMPT_DISABLED",
            "GH_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "GITHUB_TOKEN",
        ] {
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
    }

    fn run_in(directory: &Path, args: &[String]) -> Result<ProcessOutcome, String> {
        let mut command = Command::new("git");
        command.current_dir(directory);
        vmux_spawn::GitEnv.scrub(&mut command);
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
            for variable in [
                "GH_ENTERPRISE_TOKEN",
                "GH_HOST",
                "GH_PROMPT_DISABLED",
                "GH_TOKEN",
                "GITHUB_ENTERPRISE_TOKEN",
                "GITHUB_TOKEN",
            ] {
                command.env_remove(variable);
            }
        }
        command.args(args);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        Ok(ProcessOutcome::from_output(output))
    }

    fn run_global(args: &[String]) -> Result<ProcessOutcome, String> {
        let mut command = Command::new("git");
        vmux_spawn::GitEnv.scrub(&mut command);
        command.args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.fd.allow=never",
        ]);
        command.args(args);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        Ok(ProcessOutcome::from_output(output))
    }
}

impl GitProcessTask {
    pub(crate) fn spawn(wake: &VaultWake, directory: PathBuf, args: Vec<String>) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || GitProcessIo::run_in(&directory, &args)))
    }

    pub(crate) fn spawn_global(wake: &VaultWake, args: Vec<String>) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || GitProcessIo::run_global(&args)))
    }

    pub(crate) fn spawn_gh(
        wake: &VaultWake,
        directory: Option<PathBuf>,
        args: Vec<String>,
    ) -> Self {
        Self(VaultWakeHandle(wake).spawn(move || GitProcessIo::run_gh(directory, args)))
    }
}

pub(crate) struct CloudStorageIo;

impl CloudStorageIo {
    pub(crate) fn roots(provider: &str) -> Vec<PathBuf> {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Vec::new();
        };
        let prefixes: &[&str] = match provider {
            "Google Drive" => &["GoogleDrive"],
            "Dropbox" => &["Dropbox"],
            "OneDrive" => &["OneDrive"],
            _ => return Vec::new(),
        };
        let mut roots = std::fs::read_dir(home.join("Library/CloudStorage"))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                prefixes.iter().any(|prefix| name.starts_with(prefix))
            })
            .map(|entry| {
                let root = entry.path();
                if provider == "Google Drive" && root.join("My Drive").is_dir() {
                    root.join("My Drive")
                } else {
                    root
                }
            })
            .collect::<Vec<_>>();
        for fallback in prefixes.iter().map(|prefix| home.join(prefix)) {
            if fallback.is_dir() {
                roots.push(fallback);
            }
        }
        roots.sort();
        roots.dedup();
        roots
    }
}
