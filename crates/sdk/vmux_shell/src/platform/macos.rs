use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use objc2_foundation::{NSFileManager, NSString, NSURL};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskRunning, JobSet, Lane};

use crate::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellError, ShellTaskOutcome,
};

pub(crate) struct MacOsShellPlatformPlugin;

impl Plugin for MacOsShellPlatformPlugin {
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
                match Command::new("/usr/bin/open").arg(&url).status() {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "/usr/bin/open".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "/usr/bin/open".to_string(),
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
                match Command::new("/usr/bin/open").arg("-R").arg(&path).status() {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => Err(ShellError::CommandFailed {
                        program: "/usr/bin/open -R".to_string(),
                        status: status.to_string(),
                    }),
                    Err(error) => Err(ShellError::CommandLaunch {
                        program: "/usr/bin/open -R".to_string(),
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
            } else if let Some(raw) = path.to_str() {
                let ns_path = NSString::from_str(raw);
                let url = NSURL::fileURLWithPath(&ns_path);
                NSFileManager::defaultManager()
                    .trashItemAtURL_resultingItemURL_error(&url, None)
                    .map_err(|error| ShellError::Platform {
                        operation: "trash_path".to_string(),
                        message: error.localizedDescription().to_string(),
                    })
            } else {
                Err(ShellError::NonUtf8Path)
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
