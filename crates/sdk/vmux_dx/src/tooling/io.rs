use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{JobOwner, JobOwnerOps, JobPlugin, JobRequest, JobResult};

use super::{Bootstrap, Caller, Failed, Io, Owner, Received, Stage, Submitted};
use crate::driver::debug::Task;
use crate::driver::storage::StorageJob;
use crate::driver::tooling::{Lock, Scoped};
use crate::execution::Failure;
use crate::target_lock::TargetLock;

pub(super) struct IoPlugin<J: StorageJob>(std::marker::PhantomData<fn() -> J>);

impl<J: StorageJob> Default for IoPlugin<J> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<J: StorageJob> bevy_app::Plugin for IoPlugin<J> {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Task<Scoped<J>>>::default())
            .add_systems(Update, receive::<J>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J>.in_set(Stage::Submit));
    }
}

type ReceiveResults<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobResult<Task<Scoped<J>>>,
        &'static JobOwner<Task<Scoped<J>>>,
        &'static Owner,
        &'static ChildOf,
    ),
    Without<Received>,
>;

type ReceiveRequests<'w, 's> =
    Query<'w, 's, &'static OperationState, (With<Bootstrap>, Without<Failed>)>;

type SubmitPending<'w, 's, J> =
    Query<'w, 's, (Entity, &'static J, &'static Owner), (With<Io>, Without<Submitted>)>;

type SubmitRequests<'w, 's> = Query<
    'w,
    's,
    (Option<&'static Lock>, &'static OperationState),
    (With<Bootstrap>, Without<Failed>),
>;

fn receive<J: StorageJob>(
    results: ReceiveResults<J>,
    requests: ReceiveRequests,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    for (entity, result, job_owner, owner, parent) in &results {
        let valid = callers
            .get(owner.0)
            .is_ok_and(|(caller, parent)| parent.is_some_and(|parent| parent.parent() == caller.0))
            && parent.parent() == owner.0
            && JobOwnerOps(job_owner).accepts(Some(parent))
            && requests
                .get(owner.0)
                .is_ok_and(|state| *state == OperationState::Running);
        if !valid {
            commands
                .entity(entity)
                .remove::<JobResult<Task<Scoped<J>>>>();
            continue;
        }
        let result = match &result.0 {
            Ok(report) => report.result.clone(),
            Err(error) => Err(Failure::message(error.clone())),
        };
        match result {
            Ok(value) => {
                commands
                    .entity(entity)
                    .insert((value, Received, OperationState::Succeeded));
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error));
            }
        }
        commands
            .entity(entity)
            .remove::<JobResult<Task<Scoped<J>>>>();
    }
}

fn submit<J: StorageJob>(
    pending: SubmitPending<J>,
    requests: SubmitRequests,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, job, owner) in &pending {
        let Ok((lock, state)) = requests.get(owner.0) else {
            continue;
        };
        if *state != OperationState::Running
            || !callers.get(owner.0).is_ok_and(|(caller, parent)| {
                parent.is_some_and(|parent| parent.parent() == caller.0)
            })
        {
            continue;
        }
        let loan: Option<Arc<TargetLock>> = lock.map(|lock| lock.0.clone());
        let (task, flight) = Task::new(Scoped(job.clone()), loan, Vec::new(), wake.0.clone());
        commands.entity(entity).insert((
            Submitted,
            flight,
            JobRequest(task),
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}
