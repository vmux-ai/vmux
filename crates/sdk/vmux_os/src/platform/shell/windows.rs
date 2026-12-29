use std::ffi::OsString;
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::{BlockingRuntime, BlockingTaskSpawned, JobSet, JobWake, Lane};

use super::IdleShellOperation;
use crate::shell::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellError, ShellTaskOutcome,
};

pub(crate) struct WindowsShellPlatformPlugin;

impl Plugin for WindowsShellPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (submit_open_external, submit_reveal_path, submit_trash_path).in_set(JobSet::Submit),
        );
    }
}

impl From<&PendingOpenExternal> for Command {
    fn from(request: &PendingOpenExternal) -> Self {
        let mut command = Self::new("rundll32.exe");
        command.args(["url.dll,FileProtocolHandler", &request.url]);
        command
    }
}

fn submit_open_external(
    pending: Query<(Entity, &PendingOpenExternal, &OperationState), IdleShellOperation>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut command = Command::from(request);
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let outcome = if dry_run {
                    match forced_error {
                        Some(error) => Err(error),
                        None => Ok(()),
                    }
                } else {
                    match command.status() {
                        Ok(status) if status.success() => Ok(()),
                        Ok(status) => Err(ShellError::CommandFailed {
                            program: "rundll32.exe url.dll,FileProtocolHandler".to_string(),
                            status: status.to_string(),
                        }),
                        Err(error) => Err(ShellError::CommandLaunch {
                            program: "rundll32.exe url.dll,FileProtocolHandler".to_string(),
                            message: error.to_string(),
                        }),
                    }
                };
                ShellTaskOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingOpenExternal>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_reveal_path(
    pending: Query<(Entity, &PendingRevealPath, &OperationState), IdleShellOperation>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let outcome = if dry_run {
                    match forced_error {
                        Some(error) => Err(error),
                        None => Ok(()),
                    }
                } else {
                    let mut arg = OsString::from("/select,");
                    arg.push(path.as_os_str());
                    match Command::new("explorer").arg(arg).status() {
                        Ok(status) if status.success() => Ok(()),
                        Ok(status) => Err(ShellError::CommandFailed {
                            program: "explorer /select,".to_string(),
                            status: status.to_string(),
                        }),
                        Err(error) => Err(ShellError::CommandLaunch {
                            program: "explorer /select,".to_string(),
                            message: error.to_string(),
                        }),
                    }
                };
                ShellTaskOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingRevealPath>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_trash_path(
    pending: Query<(Entity, &PendingTrashPath, &OperationState), IdleShellOperation>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if BlockingTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Short, move |_| {
            let outcome = if dry_run {
                match forced_error {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            } else {
                let script = "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:VMUX_TRASH_PATH; if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
                match Command::new("powershell")
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .env("VMUX_TRASH_PATH", &path)
                    .status()
                {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "powershell recycle".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "powershell recycle".to_string(),
                        message: error.to_string(),
                    }),
                }
            };
            ShellTaskOutcome(outcome)
        })).0 {
            commands
                .entity(entity)
                .try_remove::<PendingTrashPath>()
                .try_insert(OperationState::Running);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn open_external_command_preserves_ampersand_and_shell_metacharacters_without_cmd() {
        let url = "https://example.com/search?a=1&b=2&c=%TEMP%|calc";
        let request = PendingOpenExternal {
            url: url.to_string(),
            dry_run: false,
            forced_error: None,
        };
        let command = Command::from(&request);
        assert_eq!(command.get_program(), OsStr::new("rundll32.exe"));
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(
            args,
            [OsStr::new("url.dll,FileProtocolHandler"), OsStr::new(url)]
        );
    }
}
