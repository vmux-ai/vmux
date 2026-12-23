use std::ffi::OsString;
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskRunning, JobSet, Lane};

use crate::{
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

type OpenExternalQueue<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingOpenExternal,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ShellTaskOutcome>>,
    ),
>;

type RevealPathQueue<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingRevealPath, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ShellTaskOutcome>>,
    ),
>;

type TrashPathQueue<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingTrashPath, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ShellTaskOutcome>>,
    ),
>;

fn submit_open_external(
    pending: OpenExternalQueue,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let url = request.url.clone();
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let outcome = if dry_run {
                match forced_error {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            } else {
                match Command::new("cmd").args(["/C", "start", "", &url]).status() {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "cmd /C start".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "cmd /C start".to_string(),
                        message: error.to_string(),
                    }),
                }
            };
            ShellTaskOutcome(outcome)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingOpenExternal>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_reveal_path(
    pending: RevealPathQueue,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if submit.spawn(entity, Lane::Short, move || {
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingRevealPath>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_trash_path(pending: TrashPathQueue, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let dry_run = request.dry_run;
        let forced_error = request.forced_error.clone();
        if submit.spawn(entity, Lane::Short, move || {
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingTrashPath>()
                .try_insert(OperationState::Running);
        }
    }
}
