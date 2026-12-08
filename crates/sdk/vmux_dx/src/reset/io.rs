use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{JobOwner, JobOwnerOps, JobPlugin, JobRequest, JobResult};

use super::{Failed, Io, Owner, Received, Request, Stage, Submitted};
use crate::Lease;
use crate::driver::debug::Task;
use crate::driver::reset::Scoped;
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

fn collect<J: StorageJob>(results: Returned<J>, mut commands: Commands) {
    for (entity, owner, parent, job_owner, result) in &results {
        if parent.parent() != owner.0 || !JobOwnerOps(job_owner).accepts(Some(parent)) {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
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
    requests: Query<&Request, Without<Failed>>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, owner, job) in &pending {
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = loans.get(request.context).ok().map(|lease| lease.0.clone());
        let (task, flight) = Task::new(Scoped(job.clone()), loan, Vec::new(), wake.0.clone());
        commands.entity(entity).insert((
            Submitted,
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}
