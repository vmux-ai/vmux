use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

use super::{
    AdoptHome, AdoptRoot, Before, Changed, Changing, CleaningPaths, CleanupFailed, ConfigFailure,
    ConfigPublished, Directory, Disable, EffectDone, Enable, Failure, File, ForwardReceipt,
    LinkState, Linking, Mutation, Names, NativePaths, Ready, RemoveLinks, RetryAlarm, RetryDelay,
    Rollback, Saved, Saving, Source, Stage, Target, Unlinking, Work,
};
use crate::dotfiles::DotfileLinkState;
use vmux_tool::io::{
    LinkPath, LinkPathOutcome, PathReceipt, PathReceiptOps, UnlinkPath, UnlinkPathOutcome,
};
use vmux_tool::storage::{ManifestOnly, ManifestReceipt, WriteRequest, WriteResult};
use vmux_tool::{ToolOperationFailed, ToolOperationFinished};

pub(super) struct ApplyPlugin;

impl Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retry_cleanup,
                cancel_files,
                mutate,
                (link_effects, unlink_effects),
                save,
                saved,
            )
                .chain()
                .in_set(Stage::Apply),
        )
        .add_observer(cleanup_failed)
        .add_observer(config_failed);
    }
}

fn retry_cleanup(
    failed: Query<
        (Entity, Option<&RetryDelay>),
        (
            With<Work>,
            Or<(With<CleanupFailed>, With<ConfigFailure>)>,
            Without<RetryAlarm>,
        ),
    >,
    mut alarms: Query<(Entity, &mut RetryAlarm, Option<&RetryDelay>)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let poll = vmux_ecs::TaskPoll(wake.as_deref());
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
            .remove::<(RetryAlarm, CleanupFailed, ConfigFailure)>()
            .insert(RetryDelay(next));
    }
    for (entity, delay) in &failed {
        let delay = delay
            .map(|delay| delay.0)
            .unwrap_or(Duration::from_millis(100));
        let waker = (wake.as_deref()).map_or_else(
            || std::task::Waker::noop().clone(),
            |wake: &vmux_ecs::JobWake| wake.0.clone(),
        );
        commands
            .entity(entity)
            .insert(RetryAlarm(IoTaskPool::get().spawn(async move {
                async_io::Timer::after(delay).await;
                waker.wake();
            })));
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
    let Ok(mut requester) = commands.get_entity(work.requester) else {
        return;
    };
    requester.insert((
        ToolOperationFailed(format!("dotfile rollback failed: {}", failure.0)),
        ToolOperationFinished,
        OperationState::Failed,
    ));
}

fn config_failed(
    trigger: On<Add<ConfigFailure>>,
    work: Query<(&Work, &ConfigFailure)>,
    mut commands: Commands,
) {
    let Ok((work, failure)) = work.get(trigger.event_target()) else {
        return;
    };
    let Ok(mut requester) = commands.get_entity(work.requester) else {
        return;
    };
    requester.insert((
        ToolOperationFailed(format!(
            "dotfile configuration restoration failed: {}",
            failure.0
        )),
        ToolOperationFinished,
        OperationState::Failed,
    ));
}

fn cancel_files(
    work: Query<(Entity, &OperationState, Has<Failure>, Has<Rollback>), With<Work>>,
    mut files: Query<
        (&ChildOf, &mut OperationState),
        (
            Or<(
                With<File>,
                With<Directory>,
                With<AdoptHome>,
                With<AdoptRoot>,
            )>,
            Without<Work>,
            Without<CleaningPaths>,
        ),
    >,
) {
    for (entity, state, failed, rollback) in &work {
        if rollback || !failed && *state != OperationState::Canceled {
            continue;
        }
        for (owner, mut state) in &mut files {
            if owner.parent() == entity {
                *state = OperationState::Canceled;
            }
        }
    }
}

fn mutate(
    work: Query<
        (Entity, &OperationState, Has<RemoveLinks>, &NativePaths),
        (
            With<Mutation>,
            With<Ready>,
            Without<Failure>,
            Without<Saving>,
            Without<Saved>,
        ),
    >,
    files: Query<(
        Entity,
        &ChildOf,
        &Source,
        &Target,
        &LinkState,
        Has<Changing>,
        Has<EffectDone>,
    )>,
    mut commands: Commands,
) {
    for (entity, state, removing, paths) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let mut next = None;
        let mut active = false;
        for (file, owner, source, _, _, changing, done) in &files {
            if owner.parent() != entity || done {
                continue;
            }
            if changing {
                active = true;
                break;
            }
            if next
                .as_ref()
                .is_none_or(|(_, path): &(Entity, PathBuf)| source.0 < *path)
            {
                next = Some((file, source.0.clone()));
            }
        }
        if active {
            continue;
        }
        let Some((file, _)) = next else {
            continue;
        };
        let (_, _, source, target, state, _, _) = files.get(file).unwrap();
        if removing && state.0 != DotfileLinkState::Linked
            || !removing
                && !matches!(
                    state.0,
                    DotfileLinkState::Missing | DotfileLinkState::Linked
                )
        {
            commands.entity(file).insert(EffectDone);
            continue;
        }
        let receipt = PathReceipt::default();
        let mut file = commands.entity(file);
        file.insert((
            Changing,
            ForwardReceipt(receipt.clone()),
            OperationState::Running,
        ));
        if removing {
            file.insert((
                Unlinking,
                UnlinkPath {
                    source: source.0.clone(),
                    target: target.0.clone(),
                    boundary: paths.boundary.clone(),
                    receipt,
                },
            ));
        } else {
            file.insert((
                Linking,
                LinkPath {
                    source: source.0.clone(),
                    source_may_be_missing: false,
                    target: target.0.clone(),
                    boundary: paths.boundary.clone(),
                    receipt,
                },
            ));
        }
    }
}

type LinkingFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static ForwardReceipt,
        Option<&'static LinkPathOutcome>,
        Option<&'static BlockingTaskFailed<LinkPathOutcome>>,
        Has<LinkPath>,
    ),
    (With<Changing>, With<Linking>),
>;

fn link_effects(
    files: LinkingFiles<'_, '_>,
    work: Query<Has<Failure>, With<Work>>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (file, owner, receipt, outcome, failed_task, requested) in &files {
        if captures.iter().any(|target| target.entity() == file) || requested {
            continue;
        }
        let failed = work.get(owner.parent()).unwrap_or(true);
        match (outcome, failed_task) {
            (Some(LinkPathOutcome(Ok(_))), _) => {}
            (Some(LinkPathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(error)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.error.to_string()));
            }
            (None, None) if !failed => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("dotfile mutation result is unavailable".into()));
            }
            (None, None) => {}
        }
        let mut file = commands.entity(file);
        file.remove::<(
            Changing,
            LinkPathOutcome,
            BlockingTaskFailed<LinkPathOutcome>,
            Linking,
        )>()
        .insert(EffectDone);
        if PathReceiptOps(&receipt.0).changed() {
            file.insert(Changed);
        }
    }
}

type UnlinkingFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static ForwardReceipt,
        Option<&'static UnlinkPathOutcome>,
        Option<&'static BlockingTaskFailed<UnlinkPathOutcome>>,
        Has<UnlinkPath>,
    ),
    (With<Changing>, With<Unlinking>),
>;

fn unlink_effects(
    files: UnlinkingFiles<'_, '_>,
    work: Query<Has<Failure>, With<Work>>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (file, owner, receipt, outcome, failed_task, requested) in &files {
        if captures.iter().any(|target| target.entity() == file) || requested {
            continue;
        }
        let failed = work.get(owner.parent()).unwrap_or(true);
        match (outcome, failed_task) {
            (Some(UnlinkPathOutcome(Ok(_))), _) => {}
            (Some(UnlinkPathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(error)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.error.to_string()));
            }
            (None, None) if !failed => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("dotfile mutation result is unavailable".into()));
            }
            (None, None) => {}
        }
        let mut file = commands.entity(file);
        file.remove::<(
            Changing,
            UnlinkPathOutcome,
            BlockingTaskFailed<UnlinkPathOutcome>,
            Unlinking,
        )>()
        .insert(EffectDone);
        if PathReceiptOps(&receipt.0).changed() {
            file.insert(Changed);
        }
    }
}

fn save(
    work: Query<
        (
            Entity,
            &Names,
            &Before,
            &OperationState,
            Has<Enable>,
            Has<Disable>,
        ),
        (
            With<Mutation>,
            With<Ready>,
            Without<Saved>,
            Without<Saving>,
            Without<Failure>,
        ),
    >,
    files: Query<(&ChildOf, Has<EffectDone>), With<File>>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, names, before, state, enable, disable) in &work {
        if *state != OperationState::Running
            || files
                .iter()
                .any(|(owner, done)| owner.parent() == entity && !done)
            || captures.iter().any(|target| target.entity() == entity)
        {
            continue;
        }
        if !enable && !disable {
            commands.entity(entity).insert(Saved);
            continue;
        }
        let mut desired = before.0.clone();
        for name in &names.0 {
            desired = std::mem::take(&mut desired).with_dotfile_package(name, enable);
        }
        commands.entity(entity).insert((
            Saving,
            ManifestOnly,
            WriteRequest {
                manifest: desired,
                retain_lease: true,
            },
        ));
    }
}

fn saved(
    work: Query<(Entity, &WriteResult, Option<&ManifestReceipt>), With<Saving>>,
    mut commands: Commands,
) {
    for (entity, result, receipt) in &work {
        commands.entity(entity).remove::<(Saving, WriteResult)>();
        if receipt
            .is_some_and(|receipt| vmux_tool::storage::ManifestReceiptOps(receipt).published())
        {
            commands.entity(entity).insert(ConfigPublished);
        }
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(Saved);
            }
            Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
        }
    }
}
