use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::{BlockingRuntime, BlockingTaskSpawned, JobSet, JobWake, Lane};

use super::IdleShellOperation;
use crate::shell::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellError, ShellTaskOutcome,
};

pub(crate) struct FallbackShellPlatformPlugin;

impl Plugin for FallbackShellPlatformPlugin {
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
        let _ = &request.url;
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
                    Err(ShellError::UnsupportedPlatform {
                        operation: "open_external".to_string(),
                    })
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
        let _ = &request.path;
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
                    Err(ShellError::UnsupportedPlatform {
                        operation: "reveal_path".to_string(),
                    })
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
        let _ = &request.path;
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
                    Err(ShellError::UnsupportedPlatform {
                        operation: "trash_path".to_string(),
                    })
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
