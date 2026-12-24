use std::path::PathBuf;

use bevy::prelude::*;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

use super::{
    Before, Changed, CleaningPaths, CleaningReversePaths, CleanupFailed, ConfigFailure,
    ConfigPublished, ConfigRestored, EffectDone, Failure, File, ForwardReceipt, Linking, Mutation,
    MutationFinished, NativePaths, RemoveLinks, RestoringConfig, ReverseReceipt, Reverted,
    Reverting, Rollback, Saved, Source, Stage, Target, Unlinking,
};
use vmux_tool::io::{
    CleanupPath, CleanupPathOutcome, LinkPath, LinkPathOutcome, PathReceipt, PathReceiptOps,
    UnlinkPath, UnlinkPathOutcome,
};
use vmux_tool::storage::{ManifestOnly, ReadRequest, WriteRequest, WriteResult};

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
            Has<ReadRequest>,
            Has<WriteRequest>,
            Has<ConfigFailure>,
        ),
        (With<Mutation>, With<Failure>, Without<CleanupFailed>),
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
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
                WriteRequest {
                    manifest: before.0.clone(),
                    retain_lease: true,
                },
            ));
        }
        let mut next = None;
        let mut active = false;
        for (file, owner, source, _, changed, reverting, reverted, receipt) in &files {
            if owner.parent() != entity || !changed || reverted {
                continue;
            }
            if reverting || receipt.is_some_and(|receipt| PathReceiptOps(&receipt.0).pending()) {
                active = true;
                break;
            }
            if next
                .as_ref()
                .is_none_or(|(_, path): &(Entity, PathBuf)| source.0 > *path)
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
        let (_, _, source, target, ..) = files.get(file).unwrap();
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
    work: Query<(Entity, &WriteResult), With<RestoringConfig>>,
    mut commands: Commands,
) {
    for (entity, result) in &work {
        commands
            .entity(entity)
            .remove::<(WriteResult, RestoringConfig)>();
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

type RevertedLinks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static LinkPathOutcome>,
        Option<&'static BlockingTaskFailed<LinkPathOutcome>>,
    ),
    (
        With<Reverting>,
        With<Linking>,
        Or<(
            With<LinkPathOutcome>,
            With<BlockingTaskFailed<LinkPathOutcome>>,
        )>,
    ),
>;

fn link_reverted(files: RevertedLinks<'_, '_>, mut commands: Commands) {
    for (file, owner, outcome, failed) in &files {
        commands.entity(file).remove::<(
            LinkPathOutcome,
            BlockingTaskFailed<LinkPathOutcome>,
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

type RevertedUnlinks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static UnlinkPathOutcome>,
        Option<&'static BlockingTaskFailed<UnlinkPathOutcome>>,
    ),
    (
        With<Reverting>,
        With<Unlinking>,
        Or<(
            With<UnlinkPathOutcome>,
            With<BlockingTaskFailed<UnlinkPathOutcome>>,
        )>,
    ),
>;

fn unlink_reverted(files: RevertedUnlinks<'_, '_>, mut commands: Commands) {
    for (file, owner, outcome, failed) in &files {
        commands.entity(file).remove::<(
            UnlinkPathOutcome,
            BlockingTaskFailed<UnlinkPathOutcome>,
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
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, failed, saved) in &work {
        for (file, parent, receipt, reverse, changed, reverted, reverting) in &files {
            if parent.parent() != entity {
                continue;
            }
            if !failed && saved {
                PathReceiptOps(&receipt.0).commit();
                if !PathReceiptOps(&receipt.0).pending() {
                    continue;
                }
            }
            if reverting || captures.iter().any(|capture| capture.entity() == file) {
                continue;
            }
            if let Some(reverse) = reverse {
                if reverted {
                    PathReceiptOps(&reverse.0).commit();
                }
                if PathReceiptOps(&reverse.0).pending() {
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
                || !PathReceiptOps(&receipt.0).pending()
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

type CleaningFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static CleanupPathOutcome>,
        Option<&'static BlockingTaskFailed<CleanupPathOutcome>>,
        Has<CleanupPath>,
        Has<CleaningReversePaths>,
    ),
    With<CleaningPaths>,
>;

fn paths_done(
    files: CleaningFiles<'_, '_>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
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
            BlockingTaskFailed<CleanupPathOutcome>,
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
            Has<ReadRequest>,
            Has<WriteRequest>,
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
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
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
                    || receipt.is_some_and(|receipt| PathReceiptOps(&receipt.0).pending())
                    || reverse.is_some_and(|receipt| PathReceiptOps(&receipt.0).pending())
            } else {
                !done
                    || receipt.is_some_and(|receipt| PathReceiptOps(&receipt.0).pending())
                    || reverse.is_some_and(|receipt| PathReceiptOps(&receipt.0).pending())
            };
        }
        if !pending {
            commands.entity(entity).insert(MutationFinished(count));
        }
    }
}
