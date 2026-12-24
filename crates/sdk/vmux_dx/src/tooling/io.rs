use std::fs::Metadata;
use std::marker::PhantomData;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, Lane,
};

use super::jobs::{Acquire, CreateDirectory, Fingerprint, Handoff, Lock, SourceKey};
use super::{Bootstrap, Caller, Failed, Io, Owner, Received, Stage, Submitted};
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::storage_runtime::jobs::{Capture, Done, Inspect, PathMetadata, Payload, ToolOutput};
use crate::target_lock::TargetLock;

pub(super) struct ToolingIoPlugin;

impl bevy_app::Plugin for ToolingIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<SourceKey, String>>::default(),
            BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Acquire, Arc<TargetLock>>>::default(),
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<Handoff, ()>>::default(),
        ))
        .add_systems(
            Update,
            (
                receive::<Inspect, Option<Metadata>, PathMetadata>,
                receive::<SourceKey, String, Fingerprint>,
                receive::<CreateDirectory, (), Done>,
                receive::<Acquire, Arc<TargetLock>, Lock>,
                receive::<Capture, Output, ToolOutput>,
                receive::<Handoff, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<SourceKey, String>,
                submit::<CreateDirectory, ()>,
                submit::<Acquire, Arc<TargetLock>>,
                submit::<Capture, Output>,
                submit::<Handoff, ()>,
            )
                .in_set(Stage::Submit),
        );
    }
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

type ReceiveResults<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
        &'static SubmittedParent,
        &'static Owner,
        &'static ChildOf,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<Received>,
    ),
>;

type ReceiveRequests<'w, 's> =
    Query<'w, 's, &'static OperationState, (With<Bootstrap>, Without<Failed>)>;

type SubmitPending<'w, 's, J, V> = Query<
    'w,
    's,
    (Entity, &'static J, &'static Owner, &'static ChildOf),
    (
        With<Io>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;

type SubmitRequests<'w, 's> = Query<
    'w,
    's,
    (Option<&'static Lock>, &'static OperationState),
    (With<Bootstrap>, Without<Failed>),
>;

fn receive<J, V, D>(
    results: ReceiveResults<J, V>,
    requests: ReceiveRequests,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, outcome, failed, submitted_parent, owner, parent) in &results {
        let valid = callers
            .get(owner.0)
            .is_ok_and(|(caller, parent)| parent.is_some_and(|parent| parent.parent() == caller.0))
            && parent.parent() == owner.0
            && submitted_parent.0 == parent.parent()
            && requests
                .get(owner.0)
                .is_ok_and(|state| *state == OperationState::Running);
        if !valid {
            commands
                .entity(entity)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match result {
            Ok(value) => {
                commands.entity(entity).insert((
                    D::from(value),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error));
            }
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: SubmitPending<J, V>,
    requests: SubmitRequests,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, job, owner, parent) in &pending {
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
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| {
            let result = if cancel.is_canceled() {
                Err(Failure::message("CLI bootstrap canceled"))
            } else {
                Payload::<V>::try_from((job, cancel)).map(|value| value.0)
            };
            Outcome::<J, V> {
                result,
                _guard: guard,
                _job: PhantomData,
            }
        }) {
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}
