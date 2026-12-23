use super::super::process::{VaultTasks, VaultWake};
use super::{
    AppliedMutation, ApplyMutationTask, AutomaticMerge, CapturedLocal, ConflictCopyEntry,
    HostnameTask, JsonField, MergeProgress, OpaqueConflict, ProposedMutation, ReconcileApplying,
    ReconcileCanceling, ReconcileCounts, ReconcileDone, ReconcileEntry, ReconcileMerging,
    ReconcilePhase, ReconcileRetire, ReconcileRoot, ReconcileSession, ReconcileValidating,
    ReconcileVerifying, RelativePath, RonField, TextMergeTask, TomlField, VerifyFingerprintsTask,
};
use crate::platform::{Platform, VaultPlatform};
use crate::storage::{
    EntryKind, FileTimestamp, LocalEntry, LocalFingerprint, SnapshotPath, VaultRoot,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeSet;
use std::path::Path;
use vmux_ecs::OperationTarget;

pub(super) struct CommitPlugin;

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                advance_to_validate,
                validate_tree,
                submit_verify_fingerprints,
                drain_verify_fingerprints,
                submit_apply_mutation,
                drain_apply_mutation,
                drain_canceled_session,
                retire_completed,
            )
                .chain()
                .in_set(ReconcilePhase::Commit),
        );
    }
}

fn advance_to_validate(
    progress: MergeProgress,
    mut sessions: Query<
        (Entity, &mut ReconcileCounts, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            Without<HostnameTask>,
            Without<ReconcileCanceling>,
            Without<ReconcileDone>,
        ),
    >,
    conflicts: Query<&OperationTarget, (With<ReconcileEntry>, With<OpaqueConflict>)>,
    merges: Query<&OperationTarget, (With<ReconcileEntry>, With<AutomaticMerge>)>,
    copies: Query<&OperationTarget, (With<ReconcileEntry>, With<ConflictCopyEntry>)>,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, mut counts, wake) in &mut sessions {
        if progress.has_pending(session)
            || conflicts.iter().any(|target| target.entity() == session)
        {
            continue;
        }
        counts.automatic_merges = merges
            .iter()
            .filter(|target| target.entity() == session)
            .count();
        counts.conflict_copies = copies
            .iter()
            .filter(|target| target.entity() == session)
            .count();
        tasks.notify(wake);
        commands
            .entity(session)
            .remove::<ReconcileMerging>()
            .insert(ReconcileValidating);
    }
}

fn validate_tree(
    sessions: Query<
        (Entity, &ReconcileCounts, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileValidating>,
            Without<ReconcileCanceling>,
        ),
    >,
    entries: Query<
        (
            &OperationTarget,
            &RelativePath,
            &CapturedLocal,
            Option<&ProposedMutation>,
        ),
        With<ReconcileEntry>,
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, counts, wake) in &sessions {
        let mut resulting = BTreeSet::new();
        let mut mutation_count = 0usize;
        let mut error = None;
        for (target, path, local, proposed) in &entries {
            if target.entity() != session {
                continue;
            }
            if let Some(proposed) = proposed {
                mutation_count += 1;
                if let Err(err) = SnapshotPath(&path.0).validate() {
                    error = Some(err);
                    break;
                }
                if proposed.0.is_some() {
                    resulting.insert(path.0.clone());
                }
            } else if local.0.is_some() {
                resulting.insert(path.0.clone());
            }
        }
        if error.is_none() {
            for path in &resulting {
                let mut parent = Path::new(path).parent();
                while let Some(candidate) = parent {
                    if let Some(candidate) = candidate.to_str()
                        && resulting.contains(candidate)
                    {
                        error = Some(format!(
                            "Vault has incompatible file and directory changes: {candidate}, {path}"
                        ));
                        break;
                    }
                    parent = candidate.parent();
                }
                if error.is_some() {
                    break;
                }
            }
        }
        commands.entity(session).remove::<ReconcileValidating>();
        if let Some(error) = error {
            commands.entity(session).insert(ReconcileDone(Err(error)));
        } else if mutation_count == 0 {
            commands.entity(session).insert(ReconcileDone(Ok(*counts)));
        } else {
            commands.entity(session).insert(ReconcileVerifying);
        }
        tasks.notify(wake);
    }
}

fn submit_verify_fingerprints(
    sessions: Query<
        (Entity, &ReconcileRoot, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileVerifying>,
            Without<VerifyFingerprintsTask>,
            Without<ReconcileCanceling>,
        ),
    >,
    entries: Query<
        (&OperationTarget, &RelativePath, &CapturedLocal),
        (With<ReconcileEntry>, With<ProposedMutation>),
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, root, wake) in &sessions {
        let mut expected = Vec::new();
        for (target, path, local) in &entries {
            if target.entity() != session {
                continue;
            }
            let fingerprint = local.0.as_ref().map(|entry| LocalFingerprint {
                kind: entry.kind,
                mode: entry.mode,
                size: entry.size,
                modified_secs: entry.modified_secs,
                modified_nanos: entry.modified_nanos,
            });
            expected.push((path.0.clone(), fingerprint));
        }
        let root = root.0.clone();
        let task = tasks.spawn(wake, move || {
            for (relative, expected) in &expected {
                let path = root.join(relative);
                let observed = match std::fs::symlink_metadata(&path) {
                    Ok(metadata) => {
                        let kind = if metadata.file_type().is_symlink() {
                            EntryKind::Symlink
                        } else if metadata.file_type().is_file() {
                            EntryKind::File
                        } else {
                            return Err(format!(
                                "Vault local file changed during sync: {relative}"
                            ));
                        };
                        let (modified_secs, modified_nanos) = FileTimestamp(&metadata).get();
                        Some(LocalFingerprint {
                            kind,
                            mode: Platform::file_mode(&metadata),
                            size: metadata.len(),
                            modified_secs,
                            modified_nanos,
                        })
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error.to_string()),
                };
                let matches = match (expected, observed) {
                    (Some(expected), Some(observed)) => {
                        expected.kind == observed.kind
                            && expected.mode == observed.mode
                            && expected.size == observed.size
                            && expected.modified_secs == observed.modified_secs
                            && expected.modified_nanos == observed.modified_nanos
                    }
                    (None, None) => true,
                    _ => false,
                };
                if !matches {
                    return Err(format!("Vault local file changed during sync: {relative}"));
                }
            }
            Ok(())
        });
        commands
            .entity(session)
            .insert(VerifyFingerprintsTask(task));
    }
}

fn drain_verify_fingerprints(
    mut sessions: Query<
        (
            Entity,
            &VaultWake,
            Has<ReconcileCanceling>,
            &mut VerifyFingerprintsTask,
        ),
        With<ReconcileSession>,
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, wake, canceling, mut task) in &mut sessions {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(session)
            .remove::<(VerifyFingerprintsTask, ReconcileVerifying)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(session).insert(ReconcileApplying);
            }
            Err(error) => {
                commands.entity(session).insert(ReconcileDone(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn submit_apply_mutation(
    sessions: Query<
        (Entity, &ReconcileRoot, &ReconcileCounts, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileApplying>,
            Without<ReconcileCanceling>,
        ),
    >,
    in_flight: Query<&OperationTarget, (With<ReconcileEntry>, With<ApplyMutationTask>)>,
    pending: Query<
        (Entity, &OperationTarget, &RelativePath, &ProposedMutation),
        (
            With<ReconcileEntry>,
            Without<AppliedMutation>,
            Without<ApplyMutationTask>,
        ),
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, root, counts, wake) in &sessions {
        if in_flight.iter().any(|target| target.entity() == session) {
            continue;
        }
        let mut next: Option<(Entity, &str, &Option<LocalEntry>)> = None;
        for (entity, target, path, mutation) in &pending {
            if target.entity() != session {
                continue;
            }
            if next.is_none_or(|(_, best, _)| path.0.as_str() < best) {
                next = Some((entity, path.0.as_str(), &mutation.0));
            }
        }
        let Some((entity, relative, entry)) = next else {
            commands
                .entity(session)
                .remove::<ReconcileApplying>()
                .insert(ReconcileDone(Ok(*counts)));
            tasks.notify(wake);
            continue;
        };
        let root = root.0.clone();
        let relative = relative.to_string();
        let entry = entry.clone();
        let task = tasks.spawn(wake, move || {
            VaultRoot(&root).apply_mutation(&relative, entry.as_ref())
        });
        commands.entity(entity).insert(ApplyMutationTask(task));
    }
}

fn drain_apply_mutation(
    mut apply_tasks: Query<
        (Entity, &OperationTarget, &mut ApplyMutationTask),
        With<ReconcileEntry>,
    >,
    sessions: Query<(&VaultWake, Has<ReconcileCanceling>), With<ReconcileSession>>,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (entity, target, mut task) in &mut apply_tasks {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<ApplyMutationTask>();
        let Ok((wake, canceling)) = sessions.get(target.entity()) else {
            continue;
        };
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(entity).insert(AppliedMutation);
            }
            Err(error) => {
                commands
                    .entity(target.entity())
                    .remove::<ReconcileApplying>()
                    .insert(ReconcileDone(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn drain_canceled_session(
    sessions: Query<
        (Entity, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileCanceling>,
            Without<HostnameTask>,
            Without<VerifyFingerprintsTask>,
            Without<ReconcileDone>,
        ),
    >,
    text_tasks: Query<&OperationTarget, With<TextMergeTask>>,
    apply_tasks: Query<&OperationTarget, With<ApplyMutationTask>>,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, wake) in &sessions {
        let busy = text_tasks.iter().any(|target| target.entity() == session)
            || apply_tasks.iter().any(|target| target.entity() == session);
        if busy {
            continue;
        }
        commands
            .entity(session)
            .remove::<ReconcileCanceling>()
            .insert(ReconcileDone(Err(
                "Vault reconciliation canceled".to_string()
            )));
        tasks.notify(wake);
    }
}

fn retire_completed(
    sessions: Query<Entity, (With<ReconcileSession>, With<ReconcileRetire>)>,
    entries: Query<(Entity, &OperationTarget), With<ReconcileEntry>>,
    ron_fields: Query<(Entity, &OperationTarget), With<RonField>>,
    toml_fields: Query<(Entity, &OperationTarget), With<TomlField>>,
    json_fields: Query<(Entity, &OperationTarget), With<JsonField>>,
    mut commands: Commands,
) {
    for session in &sessions {
        let mut entry_set = BTreeSet::new();
        for (entity, target) in &entries {
            if target.entity() == session {
                entry_set.insert(entity);
            }
        }
        for (entity, target) in &ron_fields {
            if entry_set.contains(&target.entity()) {
                commands.entity(entity).despawn();
            }
        }
        for (entity, target) in &toml_fields {
            if entry_set.contains(&target.entity()) {
                commands.entity(entity).despawn();
            }
        }
        for (entity, target) in &json_fields {
            if entry_set.contains(&target.entity()) {
                commands.entity(entity).despawn();
            }
        }
        for entity in entry_set {
            commands.entity(entity).despawn();
        }
        commands.entity(session).despawn();
    }
}
