use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_ecs::{Cwd, JobWake, OperationCompleted};
use vmux_job::{BlockingTaskFailed, JobSet};

use crate::core::{
    CleanupCompleted, CleanupRequest, ExtensionSet, InstallOwner, InstallRequest, LoadCompleted,
    LoadRequest, Root, Scope, WriteCompleted, WriteTaskRequest,
};

use super::jobs::{
    CleanupJob, CleanupOutcome, Clock, Executing, Lease, MaterializeJob, MaterializeOutcome,
    PendingSubmission, Queued, ReadJob, ReadOutcome, WriteJob, WriteOutcome,
};
use super::{MaterializeCompleted, MaterializeRequest};

pub(super) struct QueuePlugin;

impl Plugin for QueuePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                finish_reads.pipe(complete_operations).run_if(
                    any_with_component::<ReadOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<ReadOutcome>>),
                ),
                finish_writes.pipe(complete_operations).run_if(
                    any_with_component::<WriteOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<WriteOutcome>>),
                ),
                finish_cleanups.pipe(complete_operations).run_if(
                    any_with_component::<CleanupOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<CleanupOutcome>>),
                ),
                finish_materializations.pipe(complete_operations).run_if(
                    any_with_component::<MaterializeOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<MaterializeOutcome>>),
                ),
            )
                .in_set(JobSet::Apply)
                .before(ExtensionSet::Step),
        )
        .add_systems(
            Update,
            (
                receive_reads.run_if(on_message::<LoadRequest>),
                receive_cleanups.run_if(on_message::<CleanupRequest>),
                receive_writes.run_if(on_message::<WriteTaskRequest>),
                receive_materializations.run_if(on_message::<MaterializeRequest>),
                ApplyDeferred,
                start.run_if(any_with_component::<Queued>),
            )
                .chain()
                .after(ExtensionSet::Step),
        );
    }
}

fn receive_reads(
    mut requests: MessageReader<LoadRequest>,
    roots: Query<(Entity, &Root, &Scope)>,
    mut completed: MessageWriter<LoadCompleted>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let ticket = &request.0;
        let directory =
            std::path::PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.directory));
        if roots.iter().any(|(owner, root, _)| {
            owner != ticket.owner
                && vmux_path::PathIdentity::resolve(&root.0).as_path() == directory
        }) {
            completed.write(LoadCompleted {
                ticket: ticket.clone(),
                result: Err("extension store has multiple owners".into()),
            });
            continue;
        }
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(_, root, scope)| root.0 == ticket.directory && scope.0 == *ticket)
        {
            continue;
        }
        clock.0 = clock
            .0
            .checked_add(1)
            .expect("extension IO order exhausted");
        commands.spawn((
            Queued::bundle(ticket.clone(), directory.clone(), clock.0),
            ReadJob {
                directory,
                request: request.clone(),
            },
        ));
    }
}

fn receive_cleanups(
    mut requests: MessageReader<CleanupRequest>,
    roots: Query<(&Root, &Scope)>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.directory && scope.0 == *ticket)
        {
            continue;
        }
        let directory =
            std::path::PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.directory));
        clock.0 = clock
            .0
            .checked_add(1)
            .expect("extension IO order exhausted");
        commands.spawn((
            Queued::bundle(ticket.clone(), directory.clone(), clock.0),
            CleanupJob {
                directory,
                request: request.clone(),
            },
        ));
    }
}

fn receive_writes(
    mut requests: MessageReader<WriteTaskRequest>,
    roots: Query<(&Root, &Scope)>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.directory && scope.0 == *ticket)
        {
            continue;
        }
        let directory =
            std::path::PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.directory));
        clock.0 = clock
            .0
            .checked_add(1)
            .expect("extension IO order exhausted");
        commands.spawn((
            Queued::bundle(ticket.clone(), directory.clone(), clock.0),
            WriteJob {
                directory,
                request: request.clone(),
            },
        ));
    }
}

fn receive_materializations(
    mut requests: MessageReader<MaterializeRequest>,
    roots: Query<(&Root, &Scope)>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let ticket = &request.ticket;
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.directory && scope.0 == *ticket)
        {
            continue;
        }
        let directory =
            std::path::PathBuf::from(vmux_path::PathIdentity::resolve(&ticket.directory));
        clock.0 = clock
            .0
            .checked_add(1)
            .expect("extension IO order exhausted");
        commands.spawn((
            Queued::bundle(ticket.clone(), directory.clone(), clock.0),
            MaterializeJob {
                directory,
                request: request.clone(),
            },
        ));
    }
}

fn start(
    queued: Query<(Entity, &Cwd, &Queued, &Lease, Option<&MaterializeJob>)>,
    active: Query<&Cwd, With<Executing>>,
    roots: Query<(&Root, &Scope)>,
    installs: Query<(&InstallRequest, &InstallOwner, &vmux_ecs::OperationState)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut occupied = HashSet::new();
    for directory in &active {
        occupied.insert(directory.0.clone());
    }
    let mut pending = Vec::new();
    for (entity, directory, queued, lease, materialize) in &queued {
        pending.push((queued.0, entity, directory, &lease.0, materialize));
    }
    pending.sort_by_key(|pending| pending.0);
    for (_, entity, directory, ticket, materialize) in pending {
        if !roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.directory && scope.0 == *ticket)
        {
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(job) = materialize
            && !installs
                .get(job.request.operation)
                .is_ok_and(|(install, _, state)| {
                    install.ticket == job.request.ticket
                        && install.id == job.request.entry.id
                        && matches!(
                            state,
                            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                        )
                })
        {
            commands.entity(entity).despawn();
            continue;
        }
        if !occupied.insert(directory.0.clone()) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<Queued>()
            .insert((Executing, PendingSubmission));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type CompletedReads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ReadJob,
        Option<&'static ReadOutcome>,
        Option<&'static BlockingTaskFailed<ReadOutcome>>,
    ),
    (
        With<Executing>,
        Or<(With<ReadOutcome>, With<BlockingTaskFailed<ReadOutcome>>)>,
    ),
>;

type CompletedWrites<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static WriteJob,
        Option<&'static WriteOutcome>,
        Option<&'static BlockingTaskFailed<WriteOutcome>>,
    ),
    (
        With<Executing>,
        Or<(With<WriteOutcome>, With<BlockingTaskFailed<WriteOutcome>>)>,
    ),
>;

type CompletedCleanups<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CleanupJob,
        Option<&'static CleanupOutcome>,
        Option<&'static BlockingTaskFailed<CleanupOutcome>>,
    ),
    (
        With<Executing>,
        Or<(
            With<CleanupOutcome>,
            With<BlockingTaskFailed<CleanupOutcome>>,
        )>,
    ),
>;

type CompletedMaterializations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MaterializeJob,
        Option<&'static MaterializeOutcome>,
        Option<&'static BlockingTaskFailed<MaterializeOutcome>>,
    ),
    (
        With<Executing>,
        Or<(
            With<MaterializeOutcome>,
            With<BlockingTaskFailed<MaterializeOutcome>>,
        )>,
    ),
>;

fn finish_reads(
    tasks: CompletedReads,
    mut completed: MessageWriter<LoadCompleted>,
) -> Vec<(Entity, Result<(), String>)> {
    let mut outcomes = Vec::new();
    for (entity, job, outcome, failed) in &tasks {
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let completion = match &result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        completed.write(LoadCompleted {
            ticket: job.request.0.clone(),
            result,
        });
        outcomes.push((entity, completion));
    }
    outcomes
}

fn finish_writes(
    tasks: CompletedWrites,
    mut completed: MessageWriter<WriteCompleted>,
) -> Vec<(Entity, Result<(), String>)> {
    let mut outcomes = Vec::new();
    for (entity, job, outcome, failed) in &tasks {
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let completion = match &result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        completed.write(WriteCompleted {
            ticket: job.request.ticket.clone(),
            operation: job.request.operation,
            revision: job.request.revision,
            result,
        });
        outcomes.push((entity, completion));
    }
    outcomes
}

fn finish_cleanups(
    tasks: CompletedCleanups,
    mut completed: MessageWriter<CleanupCompleted>,
) -> Vec<(Entity, Result<(), String>)> {
    let mut outcomes = Vec::new();
    for (entity, job, outcome, failed) in &tasks {
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let completion = match &result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        completed.write(CleanupCompleted {
            ticket: job.request.ticket.clone(),
            id: job.request.id.clone(),
            profile: job.request.profile.clone(),
            result,
        });
        outcomes.push((entity, completion));
    }
    outcomes
}

fn finish_materializations(
    tasks: CompletedMaterializations,
    mut completed: MessageWriter<MaterializeCompleted>,
) -> Vec<(Entity, Result<(), String>)> {
    let mut outcomes = Vec::new();
    for (entity, job, outcome, failed) in &tasks {
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let completion = match &result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        completed.write(MaterializeCompleted {
            ticket: job.request.ticket.clone(),
            operation: job.request.operation,
            result,
        });
        outcomes.push((entity, completion));
    }
    outcomes
}

fn complete_operations(
    In(outcomes): In<Vec<(Entity, Result<(), String>)>>,
    mut commands: Commands,
) {
    for (entity, result) in outcomes {
        commands.trigger(OperationCompleted { entity, result });
        commands.entity(entity).despawn();
    }
}
