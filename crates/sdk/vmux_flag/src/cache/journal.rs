use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_job::BlockingTaskFailed;

use super::io::{
    Cleanup, CleanupOutcome, Confirm, ConfirmOutcome, Stage, SubmittedOwner, Write, WriteOutcome,
    Written,
};
#[cfg(feature = "http")]
use super::reclaim::{Clear, ClearCommitted};
use super::{
    Abandoned, ApplyPhase, Handle, Phase, Plan, RetryAt, StagePhase, Waiting, WriteFailure, Writing,
};
use crate::runtime::Now;

pub(super) struct JournalPlugin;

impl bevy_app::Plugin for JournalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<RetryWake>::default())
            .add_systems(Update, (retry, send).chain().in_set(StagePhase::Send))
            .add_systems(
                Update,
                (adopt_write, written, confirmed, cleaned)
                    .chain()
                    .in_set(ApplyPhase::Io),
            );
    }
}

struct RetryWake;

#[derive(Component)]
struct Temporary(PathBuf);

#[derive(Component)]
struct WriteReceipt {
    stage: Option<Stage>,
    temporary: Option<PathBuf>,
    error: Option<String>,
}

impl From<Result<Written, String>> for WriteReceipt {
    fn from(result: Result<Written, String>) -> Self {
        match result {
            Ok(written) => Self {
                stage: Some(written.stage),
                temporary: written.temporary,
                error: written.error,
            },
            Err(error) => Self {
                stage: None,
                temporary: None,
                error: Some(error),
            },
        }
    }
}

fn retry(
    operations: Query<(Entity, &RetryAt, Has<Deadline<RetryWake>>)>,
    clock: Res<Clock>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, deadline, has_deadline) in &operations {
        if deadline.0 <= now {
            if has_deadline {
                commands.entity(entity).remove::<Deadline<RetryWake>>();
            }
            continue;
        }
        if has_deadline {
            continue;
        }
        let delay = Duration::from_secs(deadline.0 - now);
        commands
            .entity(entity)
            .insert(Deadline::<RetryWake>::after(&clock, delay));
    }
}

fn send(
    operations: Query<
        (
            Entity,
            &ChildOf,
            &Plan,
            &Phase,
            Option<&Temporary>,
            Option<&RetryAt>,
            Has<Abandoned>,
        ),
        Without<Waiting>,
    >,
    stores: Query<&Handle>,
    now: Query<&Now>,
    #[cfg(feature = "http")] clears: Query<&Clear, Without<ClearCommitted>>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, owner, plan, phase, temporary, retry, abandoned) in &operations {
        if abandoned && *phase == Phase::Write {
            if temporary.is_some() {
                commands.entity(entity).insert(Phase::Cleanup);
            } else {
                commands.entity(owner.parent()).remove::<Writing>();
                commands.entity(entity).despawn();
            }
            continue;
        }
        if retry.is_some_and(|retry| retry.0 > now) || *phase == Phase::Accepted {
            continue;
        }
        let Ok(handle) = stores.get(owner.parent()) else {
            continue;
        };
        let mut io = commands.spawn((OperationBundle::named("flags.cache.io"), ChildOf(entity)));
        match phase {
            Phase::Write => {
                #[cfg(feature = "http")]
                let permit = clears.get(entity).ok().map(|clear| clear.permit.clone());
                #[cfg(not(feature = "http"))]
                let permit = None;
                io.insert(Write {
                    writer: handle.0.clone(),
                    operation: plan.operation,
                    bytes: plan.bytes.clone(),
                    permit,
                    #[cfg(test)]
                    fail_directory_sync: false,
                    #[cfg(test)]
                    fail_before_replacement: false,
                });
            }
            Phase::Confirm => {
                io.insert(Confirm {
                    writer: handle.0.clone(),
                    fingerprint: plan.fingerprint,
                });
            }
            Phase::Cleanup => {
                let Some(temporary) = temporary else {
                    io.despawn();
                    continue;
                };
                if temporary.0
                    != handle
                        .0
                        .path
                        .with_extension(format!("{}.tmp", plan.operation))
                {
                    io.despawn();
                    continue;
                }
                io.insert(Cleanup {
                    writer: handle.0.clone(),
                    operation: plan.operation,
                });
            }
            Phase::Accepted => {}
        }
        commands
            .entity(entity)
            .insert(Waiting)
            .remove::<(RetryAt, Deadline<RetryWake>)>();
    }
}

fn adopt_write(
    mut inputs: Query<
        (
            Entity,
            &ChildOf,
            &SubmittedOwner,
            Option<&mut WriteOutcome>,
            Option<&BlockingTaskFailed<WriteOutcome>>,
        ),
        Or<(With<WriteOutcome>, With<BlockingTaskFailed<WriteOutcome>>)>,
    >,
    mut commands: Commands,
) {
    for (entity, owner, accepted, outcome, failed) in &mut inputs {
        if accepted.0 != Some(owner.parent()) {
            commands.entity(entity).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .ok_or_else(|| "consumed cache write".to_string()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("consumed cache write".into()),
        };
        commands
            .entity(entity)
            .insert(WriteReceipt::from(outcome))
            .remove::<(WriteOutcome, BlockingTaskFailed<WriteOutcome>)>();
    }
}

fn written(
    mut inputs: Query<(Entity, &ChildOf, &SubmittedOwner, &mut WriteReceipt)>,
    operations: Query<(), With<Plan>>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, owner, accepted, mut result) in &mut inputs {
        let operation = owner.parent();
        if !operations.contains(operation) || accepted.0 != Some(owner.parent()) {
            commands.entity(entity).despawn();
            continue;
        }
        commands.entity(entity).despawn();
        let mut target = commands.entity(operation);
        target.remove::<Waiting>();
        match result.stage {
            Some(Stage::Durable) => {
                target.insert(Phase::Accepted).remove::<WriteFailure>();
            }
            stage => {
                target.insert(WriteFailure(
                    result
                        .error
                        .take()
                        .unwrap_or_else(|| "cache write was not acknowledged".into()),
                ));
                match stage {
                    Some(Stage::Replaced) => {
                        target.insert(Phase::Confirm);
                    }
                    Some(Stage::NotInstalled) => {
                        if let Some(path) = result.temporary.take() {
                            target.insert((
                                Phase::Cleanup,
                                Temporary(path),
                                RetryAt(now.saturating_add(1)),
                            ));
                        } else {
                            target.insert((Phase::Write, RetryAt(now.saturating_add(1))));
                        }
                    }
                    None => {
                        target.insert((Phase::Confirm, RetryAt(now.saturating_add(1))));
                    }
                    Some(Stage::Durable) => unreachable!(),
                }
            }
        }
    }
}

fn confirmed(
    mut inputs: Query<
        (
            Entity,
            &ChildOf,
            &SubmittedOwner,
            Option<&mut ConfirmOutcome>,
            Option<&BlockingTaskFailed<ConfirmOutcome>>,
        ),
        Or<(
            With<ConfirmOutcome>,
            With<BlockingTaskFailed<ConfirmOutcome>>,
        )>,
    >,
    operations: Query<(), With<Plan>>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, owner, accepted, outcome, failed) in &mut inputs {
        let operation = owner.parent();
        if !operations.contains(operation) || accepted.0 != Some(owner.parent()) {
            commands.entity(entity).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("consumed cache confirmation".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("consumed cache confirmation".into()),
        };
        commands.entity(entity).despawn();
        let mut target = commands.entity(operation);
        target.remove::<Waiting>();
        match outcome {
            Ok(()) => {
                target.insert(Phase::Accepted).remove::<WriteFailure>();
            }
            Err(error) => {
                target.insert((WriteFailure(error), RetryAt(now.saturating_add(1))));
            }
        }
    }
}

fn cleaned(
    mut inputs: Query<
        (
            Entity,
            &ChildOf,
            &SubmittedOwner,
            Option<&mut CleanupOutcome>,
            Option<&BlockingTaskFailed<CleanupOutcome>>,
        ),
        Or<(
            With<CleanupOutcome>,
            With<BlockingTaskFailed<CleanupOutcome>>,
        )>,
    >,
    operations: Query<(), With<Plan>>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, owner, accepted, outcome, failed) in &mut inputs {
        let operation = owner.parent();
        if !operations.contains(operation) || accepted.0 != Some(owner.parent()) {
            commands.entity(entity).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("consumed cache cleanup".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("consumed cache cleanup".into()),
        };
        commands.entity(entity).despawn();
        let mut target = commands.entity(operation);
        target.remove::<Waiting>();
        match outcome {
            Ok(()) => {
                target.insert(Phase::Write).remove::<Temporary>();
            }
            Err(error) => {
                target.insert((WriteFailure(error), RetryAt(now.saturating_add(1))));
            }
        }
    }
}
