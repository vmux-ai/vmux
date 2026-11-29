use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};

use crate::host::VaultOperationOutput;

#[derive(Component, Clone)]
pub(crate) struct RepoClaim {
    pub(crate) root: PathBuf,
    pub(crate) repository: PathBuf,
}

impl RepoClaim {
    pub(crate) fn conflicts(&self, other: &Self) -> bool {
        self.root == other.root || self.repository == other.repository
    }
}

#[derive(Component, Clone)]
pub(crate) struct VaultWake(
    pub(crate) Option<bevy::winit::EventLoopProxy<bevy::winit::WinitUserEvent>>,
);

impl VaultWake {
    pub(crate) fn from_proxy(proxy: Option<&bevy::winit::EventLoopProxyWrapper>) -> Self {
        Self(proxy.map(|wrapper| (**wrapper).clone()))
    }

    pub(crate) fn notify(&self) {
        if let Some(wake) = &self.0 {
            let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
        }
    }

    pub(crate) fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Task<T> {
        let wake = self.0.clone();
        IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                let _ = wake.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
            result
        })
    }
}

#[derive(Component)]
pub(crate) struct ActiveVaultOperation;

#[derive(Component)]
pub(crate) struct VaultOperationOutcome(pub(crate) Result<VaultOperationOutput, String>);

#[derive(Component, Clone, Debug)]
#[allow(unknown_lints, vmux_ecs_ownership)]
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
        let (executable, config_dir) =
            GitProcessTask::find_gh().ok_or_else(|| "GitHub CLI is not installed".to_string())?;
        std::fs::create_dir_all(&config_dir)
            .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
        let mut command = Command::new(executable);
        GitProcessTask::scrub_gh_env(&mut command);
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
        command
            .current_dir(directory)
            .env("GIT_TERMINAL_PROMPT", "0");
        if let Some((executable, config_dir)) = GitProcessTask::find_gh() {
            let quoted = format!("'{}'", executable.to_string_lossy().replace('\'', "'\\''"));
            let helper =
                format!("credential.https://github.com.helper=!{quoted} auth git-credential");
            command
                .args(["-c", "credential.https://github.com.helper=", "-c", &helper])
                .env("GH_CONFIG_DIR", &config_dir);
            GitProcessTask::scrub_gh_tokens(&mut command);
        }
        command.args(args);
        GitProcessTask::scrub_git_env(&mut command);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        Ok(ProcessOutcome::from_output(output))
    }

    fn run_global(args: &[String]) -> Result<ProcessOutcome, String> {
        let mut command = Command::new("git");
        command.env("GIT_TERMINAL_PROMPT", "0").args(args);
        GitProcessTask::scrub_git_env(&mut command);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        Ok(ProcessOutcome::from_output(output))
    }
}

impl GitProcessTask {
    pub(crate) fn spawn(wake: &VaultWake, directory: PathBuf, args: Vec<String>) -> Self {
        Self(wake.spawn(move || GitProcessIo::run_in(&directory, &args)))
    }

    pub(crate) fn spawn_global(wake: &VaultWake, args: Vec<String>) -> Self {
        Self(wake.spawn(move || GitProcessIo::run_global(&args)))
    }

    pub(crate) fn spawn_gh(
        wake: &VaultWake,
        directory: Option<PathBuf>,
        args: Vec<String>,
    ) -> Self {
        Self(wake.spawn(move || GitProcessIo::run_gh(directory, args)))
    }

    fn find_gh() -> Option<(PathBuf, PathBuf)> {
        let executable = std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|directory| directory.join("gh"))
                    .find(|candidate| candidate.is_file())
            })
            .or_else(|| {
                ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
                    .into_iter()
                    .map(PathBuf::from)
                    .find(|candidate| candidate.is_file())
            })?;
        let config_dir = vmux_profile::ProfilePaths::current()
            .application_data()
            .join("auth/github");
        Some((executable, config_dir))
    }

    fn scrub_gh_env(command: &mut Command) {
        command.env_remove("GH_CONFIG_DIR");
        Self::scrub_gh_tokens(command);
    }

    fn scrub_gh_tokens(command: &mut Command) {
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

    fn scrub_git_env(command: &mut Command) {
        for variable in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_COMMON_DIR",
            "GIT_CONFIG",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_GRAFT_FILE",
            "GIT_NO_REPLACE_OBJECTS",
            "GIT_PREFIX",
            "GIT_REPLACE_REF_BASE",
            "GIT_SHALLOW_FILE",
        ] {
            command.env_remove(variable);
        }
    }
}
