use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;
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
        app.add_systems(Update, (retry, send).chain().in_set(StagePhase::Send))
            .add_systems(
                Update,
                (adopt_write, written, confirmed, cleaned)
                    .chain()
                    .in_set(ApplyPhase::Io),
            );
    }
}

#[derive(Component)]
struct RetryWake(async_io::Timer);

impl RetryWake {
    fn new(delay: Duration, wake: &std::task::Waker) -> Self {
        let mut timer = async_io::Timer::after(delay);
        let mut context = std::task::Context::from_waker(wake);
        if Pin::new(&mut timer).poll(&mut context).is_ready() {
            timer = async_io::Timer::after(delay);
            let _ = Pin::new(&mut timer).poll(&mut context);
        }
        Self(timer)
    }
}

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

type PendingWrites<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Plan,
        &'static Phase,
        Option<&'static Temporary>,
        Option<&'static RetryAt>,
        Has<Abandoned>,
    ),
    Without<Waiting>,
>;

type Writes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static SubmittedOwner,
        Option<&'static mut WriteOutcome>,
        Option<&'static BlockingTaskFailed<WriteOutcome>>,
    ),
    Or<(With<WriteOutcome>, With<BlockingTaskFailed<WriteOutcome>>)>,
>;

type WriteReceipts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static SubmittedOwner,
        &'static mut WriteReceipt,
    ),
>;

type Confirms<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static SubmittedOwner,
        Option<&'static mut ConfirmOutcome>,
        Option<&'static BlockingTaskFailed<ConfirmOutcome>>,
    ),
    Or<(
        With<ConfirmOutcome>,
        With<BlockingTaskFailed<ConfirmOutcome>>,
    )>,
>;

type Cleanups<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static SubmittedOwner,
        Option<&'static mut CleanupOutcome>,
        Option<&'static BlockingTaskFailed<CleanupOutcome>>,
    ),
    Or<(
        With<CleanupOutcome>,
        With<BlockingTaskFailed<CleanupOutcome>>,
    )>,
>;

fn retry(
    mut operations: Query<(Entity, &RetryAt, Option<&mut RetryWake>)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    now: Res<Now>,
    mut commands: Commands,
) {
    let Some(wake) = wake else {
        return;
    };
    for (entity, deadline, timer) in &mut operations {
        if deadline.0 <= now.0 {
            continue;
        }
        let delay = Duration::from_secs(deadline.0 - now.0);
        match timer {
            Some(mut timer) => {
                let mut context = std::task::Context::from_waker(&wake.0);
                if Pin::new(&mut timer.0).poll(&mut context).is_ready() {
                    timer.0 = async_io::Timer::after(delay);
                    let _ = Pin::new(&mut timer.0).poll(&mut context);
                }
            }
            None => {
                commands
                    .entity(entity)
                    .insert(RetryWake::new(delay, &wake.0));
            }
        }
    }
}

fn send(
    operations: PendingWrites,
    stores: Query<&Handle>,
    now: Res<Now>,
    #[cfg(feature = "http")] clears: Query<&Clear, Without<ClearCommitted>>,
    mut commands: Commands,
) {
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
        if retry.is_some_and(|retry| retry.0 > now.0) || *phase == Phase::Accepted {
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
                if temporary.0 != handle.0.temporary(plan.operation) {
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
            .remove::<(RetryAt, RetryWake)>();
    }
}

fn adopt_write(mut inputs: Writes, mut commands: Commands) {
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
    mut inputs: WriteReceipts,
    operations: Query<(), With<Plan>>,
    now: Res<Now>,
    mut commands: Commands,
) {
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
                                RetryAt(now.0.saturating_add(1)),
                            ));
                        } else {
                            target.insert((Phase::Write, RetryAt(now.0.saturating_add(1))));
                        }
                    }
                    None => {
                        target.insert((Phase::Confirm, RetryAt(now.0.saturating_add(1))));
                    }
                    Some(Stage::Durable) => unreachable!(),
                }
            }
        }
    }
}

fn confirmed(
    mut inputs: Confirms,
    operations: Query<(), With<Plan>>,
    now: Res<Now>,
    mut commands: Commands,
) {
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
                target.insert((WriteFailure(error), RetryAt(now.0.saturating_add(1))));
            }
        }
    }
}

fn cleaned(
    mut inputs: Cleanups,
    operations: Query<(), With<Plan>>,
    now: Res<Now>,
    mut commands: Commands,
) {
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
                target.insert((WriteFailure(error), RetryAt(now.0.saturating_add(1))));
            }
        }
    }
}
