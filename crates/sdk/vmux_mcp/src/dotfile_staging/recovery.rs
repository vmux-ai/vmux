use std::time::Duration;

use bevy::prelude::*;
use vmux_ecs::{JobWake, OperationRetained, OperationState, OperationTarget, TaskPoll};
use vmux_job::BlockingTaskFailed;

use super::{
    Activated, Before, CleanupFailed, Closing, Committed, ConfigurationFailure,
    ConfigurationPublished, ConfigurationRestored, CreatingStaging, Destination, Done, Failure,
    Package, RefusedDelivery, RestoringConfiguration, RetryAlarm, RetryDelay, Returned, Returning,
    Rollback, Saving, Stage, StagedPath, Staging, Work,
};
use crate::dotfiles::ImportedDotfiles;
use vmux_artifact::temporary::{CloseTemporary, CloseTemporaryOutcome};
use vmux_tool::io::{FileIdentity, MovePath, MovePathOutcome, PathReceipt};
use vmux_tool::storage::{ManifestOnly, ReadRequest, WriteRequest, WriteResult};
use vmux_tool::{ToolOperationFailed, ToolOperationFinished, ToolOperationSucceeded};

pub(super) struct RecoveryPlugin;

impl Plugin for RecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    rollback,
                    restored_configuration,
                    return_packages,
                    returned_packages,
                )
                    .chain(),
                (close_staging, staging_closed, retry).chain(),
            )
                .chain()
                .in_set(Stage::Recovery),
        )
        .add_systems(PostUpdate, finish.after(vmux_job::JobSet::Cleanup))
        .add_observer(cleanup_failed)
        .add_observer(configuration_failed);
    }
}

fn rollback(
    work: Query<
        (
            Entity,
            Option<&Before>,
            Option<&Children>,
            Has<ConfigurationPublished>,
            Has<ConfigurationRestored>,
            Has<RestoringConfiguration>,
            Has<ReadRequest>,
            Has<WriteRequest>,
            Has<ConfigurationFailure>,
        ),
        (With<Failure>, Without<CleanupFailed>),
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, before, children, started, restored, restoring, reading, writing, failed) in &work
    {
        if reading
            || writing
            || captures.iter().any(|target| {
                target.entity() == entity
                    || children.is_some_and(|children| children.contains(&target.entity()))
            })
        {
            continue;
        }
        commands
            .entity(entity)
            .insert((Rollback, OperationState::Running));
        if !started {
            commands.entity(entity).insert(ConfigurationRestored);
        } else if !restored
            && !restoring
            && !failed
            && let Some(before) = before
        {
            commands.entity(entity).insert((
                RestoringConfiguration,
                ManifestOnly,
                WriteRequest {
                    manifest: before.0.clone(),
                    retain_lease: true,
                },
            ));
        }
    }
}

fn restored_configuration(
    work: Query<(Entity, &WriteResult), With<RestoringConfiguration>>,
    mut commands: Commands,
) {
    for (entity, result) in &work {
        commands
            .entity(entity)
            .remove::<(RestoringConfiguration, WriteResult)>();
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(ConfigurationRestored);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(ConfigurationFailure(error.clone()));
            }
        }
    }
}

fn return_packages(
    work: Query<
        (
            Entity,
            Has<ConfigurationRestored>,
            Has<ConfigurationFailure>,
        ),
        (
            With<Failure>,
            Without<CleanupFailed>,
            Without<Saving>,
            Without<RestoringConfiguration>,
            Without<ReadRequest>,
            Without<WriteRequest>,
        ),
    >,
    packages: Query<
        (
            Entity,
            &ChildOf,
            &Name,
            &StagedPath,
            &Destination,
            &FileIdentity,
            Has<Returning>,
            Has<Returned>,
        ),
        With<Activated>,
    >,
    mut commands: Commands,
) {
    for (owner, restored, failed) in &work {
        if !restored && !failed {
            continue;
        }
        let mut next = None;
        let mut pending = false;
        for (entity, parent, name, _, _, _, returning, returned) in &packages {
            if parent.parent() != owner || returned {
                continue;
            }
            if returning {
                pending = true;
                break;
            }
            if next
                .as_ref()
                .is_none_or(|(_, old): &(Entity, String)| name.as_str() > old.as_str())
            {
                next = Some((entity, name.as_str().to_string()));
            }
        }
        if pending {
            continue;
        }
        let Some((entity, _)) = next else {
            continue;
        };
        let (_, _, _, staged, destination, identity, ..) = packages.get(entity).unwrap();
        commands.entity(entity).insert((
            Returning,
            OperationState::Running,
            MovePath {
                source: destination.0.clone(),
                target: staged.0.clone(),
                expected: *identity,
                receipt: PathReceipt::default(),
            },
        ));
    }
}

type ReturnedPackages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static MovePathOutcome>,
        Option<&'static BlockingTaskFailed<MovePathOutcome>>,
    ),
    (
        With<Returning>,
        Or<(
            With<MovePathOutcome>,
            With<BlockingTaskFailed<MovePathOutcome>>,
        )>,
    ),
>;

fn returned_packages(packages: ReturnedPackages<'_, '_>, mut commands: Commands) {
    for (entity, parent, outcome, failed) in &packages {
        commands.entity(entity).remove::<(
            Returning,
            MovePathOutcome,
            BlockingTaskFailed<MovePathOutcome>,
        )>();
        match (outcome, failed) {
            (Some(MovePathOutcome(Ok(_))), _) => {
                commands.entity(entity).insert(Returned);
            }
            (Some(MovePathOutcome(Err(error))), _) => {
                commands
                    .entity(parent.parent())
                    .insert(CleanupFailed(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(parent.parent())
                    .insert(CleanupFailed(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn close_staging(
    work: Query<
        (
            Entity,
            Option<&Staging>,
            Option<&Children>,
            Has<Committed>,
            Has<Failure>,
            Has<ConfigurationRestored>,
            Has<ReadRequest>,
            Has<WriteRequest>,
            Has<CreatingStaging>,
        ),
        (Without<Closing>, Without<Done>, Without<CleanupFailed>),
    >,
    packages: Query<(&ChildOf, Has<Activated>, Has<Returned>), With<Package>>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, staging, children, committed, failed, restored, reading, writing, creating) in
        &work
    {
        if !committed && (!failed || !restored) {
            continue;
        }
        if reading
            || writing
            || creating
            || captures.iter().any(|target| {
                target.entity() == entity
                    || children.is_some_and(|children| children.contains(&target.entity()))
            })
        {
            continue;
        }
        if failed
            && packages
                .iter()
                .any(|(owner, active, returned)| owner.parent() == entity && active && !returned)
        {
            continue;
        }
        if let Some(staging) = staging {
            commands.entity(entity).insert((
                Closing,
                CloseTemporary {
                    staging: staging.0.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert(Done);
        }
    }
}

type ClosingStagingWork<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static CloseTemporaryOutcome>,
        Option<&'static BlockingTaskFailed<CloseTemporaryOutcome>>,
    ),
    (
        With<Closing>,
        Or<(
            With<CloseTemporaryOutcome>,
            With<BlockingTaskFailed<CloseTemporaryOutcome>>,
        )>,
    ),
>;

fn staging_closed(work: ClosingStagingWork<'_, '_>, mut commands: Commands) {
    for (entity, outcome, failed) in &work {
        commands.entity(entity).remove::<(
            Closing,
            CloseTemporaryOutcome,
            BlockingTaskFailed<CloseTemporaryOutcome>,
        )>();
        match (outcome, failed) {
            (Some(CloseTemporaryOutcome(Ok(()))), _) => {
                commands.entity(entity).insert(Done);
            }
            (Some(CloseTemporaryOutcome(Err(error))), _) => {
                commands.entity(entity).insert(CleanupFailed(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(CleanupFailed(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn retry(
    failed: Query<
        (Entity, Option<&RetryDelay>),
        (
            With<Work>,
            Or<(With<CleanupFailed>, With<ConfigurationFailure>)>,
            Without<RetryAlarm>,
        ),
    >,
    mut alarms: Query<(Entity, &mut RetryAlarm, Option<&RetryDelay>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut alarm, delay) in &mut alarms {
        if poll.poll(&mut alarm.0).is_none() {
            continue;
        }
        let next = delay
            .map(|delay| delay.0.saturating_mul(2))
            .unwrap_or(Duration::from_millis(200))
            .min(Duration::from_secs(2));
        commands
            .entity(entity)
            .remove::<(RetryAlarm, CleanupFailed, ConfigurationFailure)>()
            .insert(RetryDelay(next));
    }
    for (entity, delay) in &failed {
        let delay = delay
            .map(|delay| delay.0)
            .unwrap_or(Duration::from_millis(100));
        let waker = (wake.as_deref()).map_or_else(
            || std::task::Waker::noop().clone(),
            |wake: &JobWake| wake.0.clone(),
        );
        commands
            .entity(entity)
            .insert(RetryAlarm(bevy::tasks::IoTaskPool::get().spawn(
                async move {
                    async_io::Timer::after(delay).await;
                    waker.wake();
                },
            )));
    }
}

fn cleanup_failed(
    trigger: On<Add<CleanupFailed>>,
    work: Query<(&Work, &CleanupFailed)>,
    mut commands: Commands,
) {
    let Ok((work, failure)) = work.get(trigger.event_target()) else {
        return;
    };
    if let Ok(mut requester) = commands.get_entity(work.requester) {
        requester.insert((
            ToolOperationFailed(format!("dotfile import cleanup failed: {}", failure.0)),
            ToolOperationFinished,
            OperationState::Failed,
        ));
    }
}

fn configuration_failed(
    trigger: On<Add<ConfigurationFailure>>,
    work: Query<(&Work, &ConfigurationFailure)>,
    mut commands: Commands,
) {
    let Ok((work, failure)) = work.get(trigger.event_target()) else {
        return;
    };
    if let Ok(mut requester) = commands.get_entity(work.requester) {
        requester.insert((
            ToolOperationFailed(format!(
                "dotfile import configuration recovery failed: {}",
                failure.0
            )),
            ToolOperationFinished,
            OperationState::Failed,
        ));
    }
}

fn finish(
    work: Query<
        (
            Entity,
            &Work,
            Option<&Children>,
            Option<&Failure>,
            Has<RefusedDelivery>,
        ),
        (With<Done>, Without<CleanupFailed>),
    >,
    packages: Query<&ChildOf, With<Package>>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
    wake: Option<Res<JobWake>>,
) {
    for (entity, work, children, failure, refused) in &work {
        if captures.iter().any(|target| {
            target.entity() == entity
                || children.is_some_and(|children| children.contains(&target.entity()))
        }) {
            continue;
        }
        if let Ok(mut requester) = commands.get_entity(work.requester) {
            if let Some(failure) = failure {
                requester.insert((
                    ToolOperationFailed(failure.0.clone()),
                    ToolOperationFinished,
                ));
            } else if refused {
                requester.insert((
                    ToolOperationFailed("import result owner changed after commit".into()),
                    ToolOperationFinished,
                ));
            } else {
                let count = packages
                    .iter()
                    .filter(|owner| owner.parent() == entity)
                    .count();
                requester.insert((
                    ImportedDotfiles { packages: count },
                    ToolOperationSucceeded(format!("imported {count} dotfile package(s)")),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            }
            if !work.retained {
                requester.remove::<OperationRetained>();
            }
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
