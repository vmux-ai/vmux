use super::super::process::VaultWake;
use super::{
    AppliedMutation, ApplyMutationTask, AutomaticMerge, CapturedLocal, ConflictCopyEntry,
    HostnameTask, JsonField, OpaqueConflict, ProposedMutation, ReconcileApplying,
    ReconcileCanceling, ReconcileCounts, ReconcileDone, ReconcileEntry, ReconcileMergeReady,
    ReconcileMerging, ReconcilePhase, ReconcileRetire, ReconcileRoot, ReconcileSession,
    ReconcileValidating, ReconcileVerifying, RelativePath, RonField, TextMergeTask, TomlField,
    VerifyFingerprintsTask,
};
use crate::storage::{
    LocalEntry, LocalFingerprint, SnapshotPath, VaultFingerprintVerifier, VaultRoot,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeSet;
use std::path::Path;
use std::task::Waker;
use vmux_ecs::{JobWake, OperationTarget, TaskPoll};

pub(super) struct CommitPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Verify,
    Apply,
}

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Verify, Step::Apply)
                .chain()
                .in_set(ReconcilePhase::Commit),
        )
        .add_systems(
            Update,
            (
                (
                    advance_to_validate,
                    validate_tree,
                    submit_verify_fingerprints,
                    drain_verify_fingerprints,
                )
                    .chain()
                    .in_set(Step::Verify),
                (
                    submit_apply_mutation,
                    drain_apply_mutation,
                    drain_canceled_session,
                    retire_completed,
                )
                    .chain()
                    .in_set(Step::Apply),
            ),
        );
    }
}

fn advance_to_validate(
    mut sessions: Populated<
        (Entity, &mut ReconcileCounts, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            With<ReconcileMergeReady>,
            Without<HostnameTask>,
            Without<ReconcileCanceling>,
            Without<ReconcileDone>,
        ),
    >,
    conflicts: Query<&OperationTarget, (With<ReconcileEntry>, With<OpaqueConflict>)>,
    merges: Query<&OperationTarget, (With<ReconcileEntry>, With<AutomaticMerge>)>,
    copies: Query<&OperationTarget, (With<ReconcileEntry>, With<ConflictCopyEntry>)>,
    mut commands: Commands,
) {
    for (session, mut counts, wake) in &mut sessions {
        if conflicts.iter().any(|target| target.entity() == session) {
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
        commands
            .entity(session)
            .remove::<(ReconcileMerging, ReconcileMergeReady)>()
            .insert(ReconcileValidating);
    }
}

fn validate_tree(
    sessions: Populated<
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
                if let Err(err) = <()>::try_from(SnapshotPath(&path.0)) {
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_verify_fingerprints(
    sessions: Populated<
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
    job_wake: Option<Res<JobWake>>,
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
        let task = VerifyFingerprintsTask::from((wake, job_wake.as_deref(), move || {
            <()>::try_from(VaultFingerprintVerifier {
                root: &root,
                expected: &expected,
            })
        }));
        commands.entity(session).insert(task);
    }
}

fn drain_verify_fingerprints(
    mut sessions: Populated<
        (
            Entity,
            &VaultWake,
            Has<ReconcileCanceling>,
            &mut VerifyFingerprintsTask,
        ),
        With<ReconcileSession>,
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (session, wake, canceling, mut task) in &mut sessions {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(session)
            .remove::<(VerifyFingerprintsTask, ReconcileVerifying)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_apply_mutation(
    sessions: Populated<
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
    job_wake: Option<Res<JobWake>>,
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        };
        let root = root.0.clone();
        let relative = relative.to_string();
        let entry = entry.clone();
        let task = ApplyMutationTask::from((wake, job_wake.as_deref(), move || {
            <()>::try_from(VaultRoot {
                root: &root,
                relative: &relative,
                entry: entry.as_ref(),
            })
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_apply_mutation(
    mut apply_tasks: Query<
        (Entity, &OperationTarget, &mut ApplyMutationTask),
        With<ReconcileEntry>,
    >,
    sessions: Query<(&VaultWake, Has<ReconcileCanceling>), With<ReconcileSession>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, target, mut task) in &mut apply_tasks {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<ApplyMutationTask>();
        let Ok((wake, canceling)) = sessions.get(target.entity()) else {
            continue;
        };
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_canceled_session(
    sessions: Populated<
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn retire_completed(
    sessions: Populated<Entity, (With<ReconcileSession>, With<ReconcileRetire>)>,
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
