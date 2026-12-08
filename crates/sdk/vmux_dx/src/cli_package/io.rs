use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{JobOwner, JobOwnerOps, JobPlugin, JobRequest, JobResult};

use super::{AcceptedIo, Failed, Io, Owner, Received, Scope, Stage, Submitted, Witness};
use crate::Lease;
use crate::driver::cli_package::{Directory, Scoped};
use crate::driver::debug::Task;
use crate::driver::storage::StorageJob;
use crate::execution::Failure;

type Returned<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        &'static ChildOf,
        &'static JobOwner<Task<Scoped<J>>>,
        &'static JobResult<Task<Scoped<J>>>,
    ),
    Without<Received>,
>;
type Queued<'w, 's, J> =
    Query<'w, 's, (Entity, &'static Owner, &'static J), (With<Io>, Without<Submitted>)>;

pub(super) struct IoPlugin<J: StorageJob>(std::marker::PhantomData<fn() -> J>);

impl<J: StorageJob> Default for IoPlugin<J> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<J: StorageJob> bevy_app::Plugin for IoPlugin<J> {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Task<Scoped<J>>>::default())
            .add_systems(Update, collect::<J>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J>.in_set(Stage::Submit));
    }
}

fn collect<J: StorageJob>(
    results: Returned<J>,
    accepted: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    mut commands: Commands,
) {
    for (entity, owner, parent, job_owner, result) in &results {
        let current = accepted.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current || parent.parent() != owner.0 || !JobOwnerOps(job_owner).accepts(Some(parent)) {
            commands
                .entity(entity)
                .insert(Received)
                .remove::<JobResult<Task<Scoped<J>>>>();
            continue;
        }
        match &result.0 {
            Ok(report) => match &report.result {
                Ok(value) => {
                    commands.entity(entity).insert((
                        value.clone(),
                        Received,
                        OperationState::Succeeded,
                    ));
                }
                Err(error) => {
                    commands.entity(owner.0).insert(Failed(error.clone()));
                }
            },
            Err(error) => {
                commands
                    .entity(owner.0)
                    .insert(Failed(Failure::message(error.clone())));
            }
        }
        commands
            .entity(entity)
            .remove::<JobResult<Task<Scoped<J>>>>();
    }
}

fn submit<J: StorageJob>(
    pending: Queued<J>,
    scopes: Query<&Scope, Without<Failed>>,
    staging: Query<&Directory>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, owner, job) in &pending {
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let temporary = staging
            .get(owner.0)
            .ok()
            .map(|directory| directory.0.clone());
        let (task, flight) = Task::new(
            Scoped(job.clone()),
            loan,
            temporary.into_iter().collect(),
            wake.0.clone(),
        );
        commands.spawn((
            Witness {
                owner: owner.0,
                context: scope.context,
            },
            flight.clone(),
            Name::new("Standalone CLI native IO"),
            vmux_ecs::CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            AcceptedIo {
                context: scope.context,
                attempt: scope.attempt,
            },
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}
