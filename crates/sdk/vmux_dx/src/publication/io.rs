use std::fs::Metadata;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, Lane,
};

use super::{
    Aborting, Backup, Drained, Failed, Io, Move, Owner, Purpose, PurposeKind, Received, Request,
    Stage, State, Submitted,
};
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::reset::jobs::Rename;
use crate::storage_runtime::jobs::{Done, Inspect, PathMetadata, Payload, Remove};

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

type Returned<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        &'static ChildOf,
        &'static SubmittedParent,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<Received>,
    ),
>;

type Pending<'w, 's, J, V> = Query<
    'w,
    's,
    (Entity, &'static Owner, &'static ChildOf, &'static J),
    (
        With<Io>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;

type CollectMoves<'w, 's> = Query<'w, 's, Option<&'static Backup>, With<Move>>;

pub(super) struct PublicationIoPlugin;

impl bevy_app::Plugin for PublicationIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<Rename, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
        ))
        .add_systems(
            Update,
            (
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<Rename, (), Done>,
                collect::<Remove, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<Rename, ()>,
                submit::<Remove, ()>,
            )
                .in_set(Stage::Submit),
        );
    }
}

fn collect<J, V, D>(
    results: Returned<J, V>,
    failed: Query<(), With<Failed>>,
    purposes: Query<&Purpose>,
    moves: CollectMoves,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed_task) in &results {
        if parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            continue;
        }
        let value = match (outcome, failed_task) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match value {
            Ok(value) => {
                commands.entity(entity).insert((
                    D::from(value),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                if !failed.contains(owner.0) {
                    commands.entity(owner.0).insert(Failed(error));
                }
                commands.entity(owner.0).insert(Aborting);
                commands.entity(entity).insert(OperationState::Failed);
                if let Ok(purpose) = purposes.get(entity) {
                    match purpose {
                        Purpose {
                            kind: PurposeKind::Backup,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::BackupFailed);
                        }
                        Purpose {
                            kind: PurposeKind::Publish,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(
                                if moves.get(*target).is_ok_and(|backup| backup.is_some()) {
                                    State::BackedUp
                                } else {
                                    State::Prepared
                                },
                            );
                        }
                        Purpose {
                            kind: PurposeKind::Restore,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::RestoreFailed);
                        }
                        Purpose {
                            kind: PurposeKind::Rollback,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::Removing);
                        }
                        Purpose {
                            kind: PurposeKind::BackupProbe,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::RestoreFailed);
                        }
                        _ => {}
                    }
                }
            }
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Pending<J, V>,
    requests: Query<&Request, Without<Drained>>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, owner, parent, job) in &pending {
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = request.lease.clone();
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            loan,
            vec![request.staging.clone()],
            complete,
            wake.0.clone(),
            None,
        ));
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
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
