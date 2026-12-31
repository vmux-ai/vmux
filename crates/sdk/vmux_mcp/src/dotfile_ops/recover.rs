use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::WorkerTaskFailed;

use super::{
    Before, Changed, CleaningPaths, CleaningReversePaths, CleanupFailed, ConfigFailure,
    ConfigPublished, ConfigRestored, EffectDone, Failure, File, ForwardReceipt, Linking, Mutation,
    MutationFinished, NativePaths, RemoveLinks, RestoringConfig, ReverseReceipt, Reverted,
    Reverting, Rollback, Saved, Source, Stage, Target, Unlinking,
};
use vmux_tool::io::{
    CleanupPath, CleanupPathOutcome, LinkPath, LinkPathOutcome, PathReceipt, PathReceiptCommit,
    PathReceiptStatus, UnlinkPath, UnlinkPathOutcome,
};
use vmux_tool::storage::{ManifestOnly, ReadSpec, WriteOutcome, WriteSpec};

pub(super) struct RecoverPlugin;

impl Plugin for RecoverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, rollback.in_set(Stage::Rollback))
            .add_systems(Update, restored_config.in_set(Stage::RestoreConfig))
            .add_systems(
                Update,
                (link_reverted, unlink_reverted).in_set(Stage::RevertLinks),
            )
            .add_systems(
                Update,
                (paths, paths_done, mutation_completed)
                    .chain()
                    .in_set(Stage::CleanupPaths),
            );
    }
}

fn rollback(
    work: Query<
        (
            Entity,
            &Before,
            &NativePaths,
            Option<&Children>,
            Has<ConfigPublished>,
            Has<ConfigRestored>,
            Has<RestoringConfig>,
            Has<RemoveLinks>,
            Has<ReadSpec>,
            Has<WriteSpec>,
            Has<ConfigFailure>,
        ),
        (With<Mutation>, With<Failure>, Without<CleanupFailed>),
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    files: Query<(
        Entity,
        &ChildOf,
        &Source,
        &Target,
        Has<Changed>,
        Has<Reverting>,
        Has<Reverted>,
        Option<&ReverseReceipt>,
    )>,
    mut commands: Commands,
) {
    for (
        entity,
        before,
        paths,
        children,
        saved,
        restored,
        restoring,
        removing,
        reading,
        writing,
        config_failed,
    ) in &work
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
        if saved && !restored && !restoring && !config_failed {
            commands.entity(entity).insert((
                RestoringConfig,
                ManifestOnly,
                WriteSpec {
                    manifest: before.0.clone(),
                    retain_lease: true,
                },
            ));
        }
        let mut next: Option<(Entity, &Source, &Target)> = None;
        let mut active = false;
        for (file, owner, source, target, changed, reverting, reverted, receipt) in &files {
            if owner.parent() != entity || !changed || reverted {
                continue;
            }
            if reverting
                || receipt.is_some_and(|receipt| PathReceiptStatus::from(&receipt.0).pending)
            {
                active = true;
                break;
            }
            if next.is_none_or(|(_, path, _)| source.0 > path.0) {
                next = Some((file, source, target));
            }
        }
        if active {
            continue;
        }
        let Some((file, source, target)) = next else {
            continue;
        };
        let receipt = PathReceipt::default();
        let mut file = commands.entity(file);
        file.insert((
            Reverting,
            OperationState::Running,
            ReverseReceipt(receipt.clone()),
        ));
        if removing {
            file.insert((
                Linking,
                LinkPath {
                    source: source.0.clone(),
                    source_may_be_missing: true,
                    target: target.0.clone(),
                    boundary: paths.boundary.clone(),
                    receipt,
                },
            ));
        } else {
            file.insert((
                Unlinking,
                UnlinkPath {
                    source: source.0.clone(),
                    target: target.0.clone(),
                    boundary: paths.boundary.clone(),
                    receipt,
                },
            ));
        }
    }
}

fn restored_config(
    work: Query<(Entity, &WriteOutcome), With<RestoringConfig>>,
    mut commands: Commands,
) {
    for (entity, result) in &work {
        commands
            .entity(entity)
            .remove::<(WriteOutcome, RestoringConfig)>();
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(ConfigRestored);
            }
            Err(error) => {
                commands.entity(entity).insert(ConfigFailure(error.clone()));
            }
        }
    }
}

fn link_reverted(
    files: Query<
        (
            Entity,
            &ChildOf,
            Option<&LinkPathOutcome>,
            Option<&WorkerTaskFailed<LinkPathOutcome>>,
        ),
        (
            With<Reverting>,
            With<Linking>,
            Or<(
                With<LinkPathOutcome>,
                With<WorkerTaskFailed<LinkPathOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (file, owner, outcome, failed) in &files {
        commands.entity(file).remove::<(
            LinkPathOutcome,
            WorkerTaskFailed<LinkPathOutcome>,
            Reverting,
            Linking,
        )>();
        match (outcome, failed) {
            (Some(LinkPathOutcome(Ok(_))), _) => {
                commands.entity(file).insert(Reverted);
            }
            (Some(LinkPathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn unlink_reverted(
    files: Query<
        (
            Entity,
            &ChildOf,
            Option<&UnlinkPathOutcome>,
            Option<&WorkerTaskFailed<UnlinkPathOutcome>>,
        ),
        (
            With<Reverting>,
            With<Unlinking>,
            Or<(
                With<UnlinkPathOutcome>,
                With<WorkerTaskFailed<UnlinkPathOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (file, owner, outcome, failed) in &files {
        commands.entity(file).remove::<(
            UnlinkPathOutcome,
            WorkerTaskFailed<UnlinkPathOutcome>,
            Reverting,
            Unlinking,
        )>();
        match (outcome, failed) {
            (Some(UnlinkPathOutcome(Ok(_))), _) => {
                commands.entity(file).insert(Reverted);
            }
            (Some(UnlinkPathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn paths(
    work: Query<(Entity, Has<Failure>, Has<Saved>), (With<Mutation>, Without<CleanupFailed>)>,
    files: Query<
        (
            Entity,
            &ChildOf,
            &ForwardReceipt,
            Option<&ReverseReceipt>,
            Has<Changed>,
            Has<Reverted>,
            Has<Reverting>,
        ),
        Without<CleaningPaths>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    mut commands: Commands,
) {
    for (entity, failed, saved) in &work {
        for (file, parent, receipt, reverse, changed, reverted, reverting) in &files {
            if parent.parent() != entity {
                continue;
            }
            if !failed && saved {
                let _ = PathReceiptCommit::from(&receipt.0);
                if !PathReceiptStatus::from(&receipt.0).pending {
                    continue;
                }
            }
            if reverting || captures.iter().any(|capture| capture.entity() == file) {
                continue;
            }
            if let Some(reverse) = reverse {
                if reverted {
                    let _ = PathReceiptCommit::from(&reverse.0);
                }
                if PathReceiptStatus::from(&reverse.0).pending {
                    commands.entity(file).insert((
                        CleaningPaths,
                        CleaningReversePaths,
                        OperationState::Running,
                        CleanupPath {
                            receipt: reverse.0.clone(),
                        },
                    ));
                    continue;
                }
                commands.entity(file).remove::<ReverseReceipt>();
            }
            if failed && changed && !reverted
                || !PathReceiptStatus::from(&receipt.0).pending
                || captures.iter().any(|capture| capture.entity() == file)
            {
                continue;
            }
            commands.entity(file).insert((
                CleaningPaths,
                OperationState::Running,
                CleanupPath {
                    receipt: receipt.0.clone(),
                },
            ));
        }
    }
}

fn paths_done(
    files: Query<
        (
            Entity,
            &ChildOf,
            Option<&CleanupPathOutcome>,
            Option<&WorkerTaskFailed<CleanupPathOutcome>>,
            Has<CleanupPath>,
            Has<CleaningReversePaths>,
        ),
        With<CleaningPaths>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    mut commands: Commands,
) {
    for (file, parent, outcome, failed, requested, reverse) in &files {
        if requested || captures.iter().any(|capture| capture.entity() == file) {
            continue;
        }
        commands.entity(file).remove::<(
            CleaningPaths,
            CleaningReversePaths,
            CleanupPathOutcome,
            WorkerTaskFailed<CleanupPathOutcome>,
        )>();
        match (outcome, failed) {
            (Some(CleanupPathOutcome(Ok(_))), _) => {
                if reverse {
                    commands.entity(file).remove::<ReverseReceipt>();
                }
            }
            (Some(CleanupPathOutcome(Err(error))), _) => {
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

fn mutation_completed(
    work: Query<
        (
            Entity,
            Option<&Children>,
            Has<Failure>,
            Has<ConfigPublished>,
            Has<ConfigRestored>,
            Has<Saved>,
            Has<ReadSpec>,
            Has<WriteSpec>,
        ),
        (
            With<Mutation>,
            Without<MutationFinished>,
            Without<CleanupFailed>,
        ),
    >,
    files: Query<
        (
            &ChildOf,
            Has<Changed>,
            Has<Reverted>,
            Has<EffectDone>,
            Option<&ForwardReceipt>,
            Option<&ReverseReceipt>,
        ),
        With<File>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    mut commands: Commands,
) {
    for (entity, children, failed, started_save, restored, saved, reading, writing) in &work {
        if reading
            || writing
            || captures.iter().any(|target| {
                target.entity() == entity
                    || children.is_some_and(|children| children.contains(&target.entity()))
            })
        {
            continue;
        }
        if failed && started_save && !restored || !failed && !saved {
            continue;
        }
        let mut count = 0;
        let mut pending = false;
        for (owner, changed, reverted, done, receipt, reverse) in &files {
            if owner.parent() != entity {
                continue;
            }
            count += usize::from(changed);
            pending |= if failed {
                changed && !reverted
                    || receipt.is_some_and(|receipt| PathReceiptStatus::from(&receipt.0).pending)
                    || reverse.is_some_and(|receipt| PathReceiptStatus::from(&receipt.0).pending)
            } else {
                !done
                    || receipt.is_some_and(|receipt| PathReceiptStatus::from(&receipt.0).pending)
                    || reverse.is_some_and(|receipt| PathReceiptStatus::from(&receipt.0).pending)
            };
        }
        if !pending {
            commands.entity(entity).insert(MutationFinished(count));
        }
    }
}
