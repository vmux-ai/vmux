use std::env;
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use url::Url;
use vmux_ecs::OperationState;
use vmux_job::{BlockingRuntime, BlockingTaskSpawned, JobSet, JobWake, Lane};

use super::IdleShellOperation;
use crate::shell::{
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
        let url = request.url.clone();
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
                    let absolute = if path.is_absolute() {
                        path
                    } else {
                        env::current_dir()
                            .map(|cwd| cwd.join(&path))
                            .unwrap_or_else(|_| path)
                    };
                    let dbus_ok = Url::from_file_path(&absolute).is_ok_and(|file_url| {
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
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingTrashPath>()
                .try_insert(OperationState::Running);
        }
    }
}
