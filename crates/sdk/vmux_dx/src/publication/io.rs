use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{Job, JobOwner, JobOwnership, JobPlugin, JobRequest, JobResult};

use super::{
    Aborting, Backup, Drained, Failed, Io, Move, Owner, Purpose, PurposeKind, Received, Request,
    Stage, State, Submitted,
};
use crate::debug::jobs::Task;
use crate::execution::Failure;
use crate::storage_runtime::jobs::StorageJob;

struct Scoped<J: StorageJob>(J);

impl<J: StorageJob> Clone for Scoped<J> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<J: StorageJob> Job for Scoped<J> {
    type Output = Result<J::Data, Failure>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        self.0.lane()
    }

    fn run_with_cancel(self, cancel: &vmux_job::CancelToken) -> Self::Output {
        self.0.run_with_cancel(cancel)
    }
}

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
type Pending<'w, 's, J> =
    Query<'w, 's, (Entity, &'static Owner, &'static J), (With<Io>, Without<Submitted>)>;

type CollectMoves<'w, 's> = Query<'w, 's, Option<&'static Backup>, With<Move>>;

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
    failed: Query<(), With<Failed>>,
    purposes: Query<&Purpose>,
    moves: CollectMoves,
    mut commands: Commands,
) {
    for (entity, owner, parent, job_owner, result) in &results {
        if parent.parent() != owner.0 || !job_owner.accepts(Some(parent)) {
            continue;
        }
        let value = match &result.0 {
            Ok(report) => report.result.clone(),
            Err(error) => Err(Failure::message(error.clone())),
        };
        match value {
            Ok(value) => {
                commands
                    .entity(entity)
                    .insert((value, Received, OperationState::Succeeded));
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
            .remove::<JobResult<Task<Scoped<J>>>>();
    }
}

fn submit<J: StorageJob>(
    pending: Pending<J>,
    requests: Query<&Request, Without<Drained>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, owner, job) in &pending {
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = request.lease.clone();
        let (task, flight) = Task::new(
            Scoped(job.clone()),
            loan,
            vec![request.staging.clone()],
            wake.0.clone(),
        );
        commands.entity(entity).insert((
            Submitted,
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}
