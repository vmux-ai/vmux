use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskRunning, JobSet, Lane};

use crate::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellError, ShellTaskOutcome,
};

pub(crate) struct LinuxShellPlatformPlugin;

impl Plugin for LinuxShellPlatformPlugin {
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
                match Command::new("xdg-open").arg(&url).status() {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "xdg-open".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "xdg-open".to_string(),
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
                let absolute = if path.is_absolute() {
                    path
                } else {
                    std::env::current_dir()
                        .map(|cwd| cwd.join(&path))
                        .unwrap_or_else(|_| path)
                };
                let dbus_ok = url::Url::from_file_path(&absolute).is_ok_and(|file_url| {
                    let uri_arg = format!("array:string:{file_url}");
                    Command::new("dbus-send")
                        .args([
                            "--session",
                            "--dest=org.freedesktop.FileManager1",
                            "--type=method_call",
                            "/org/freedesktop/FileManager1",
                            "org.freedesktop.FileManager1.ShowItems",
                            &uri_arg,
                            "string:",
                        ])
                        .status()
                        .is_ok_and(|status| status.success())
                });
                if dbus_ok {
                    Ok(())
                } else {
                    let target = if absolute.is_dir() {
                        absolute.as_path()
                    } else {
                        absolute.parent().unwrap_or(absolute.as_path())
                    };
                    match Command::new("xdg-open").arg(target).status() {
                        Ok(status) if status.success() => Ok(()),
                        Ok(status) => Err(ShellError::CommandFailed {
                            program: "xdg-open".to_string(),
                            status: status.to_string(),
                        }),
                        Err(error) => Err(ShellError::CommandLaunch {
                            program: "xdg-open".to_string(),
                            message: error.to_string(),
                        }),
                    }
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
                match Command::new("gio")
                    .arg("trash")
                    .arg("--")
                    .arg(&path)
                    .status()
                {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "gio trash".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "gio trash".to_string(),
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
