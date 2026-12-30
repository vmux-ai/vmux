use super::super::process::VaultWake;
use super::{
    AutomaticMerge, BaselineFile, CapturedLocal, ConflictCopyEntry, ConflictLabel, HostnameTask,
    JsonField, MergingReconcileSession, OpaqueConflict, PendingJsonMerge, PendingLocalTextMerge,
    PendingRonMerge, PendingTomlMerge, PendingUnionTextMerge, ProposedMutation, ReconcileCanceling,
    ReconcileDone, ReconcileEntry, ReconcileMergeReady, ReconcileMerging, ReconcilePhase,
    ReconcileSession, RelativePath, RemoteFile, RequireValidRon, RonField, TextMergeTask,
    TomlField, UnclassifiedEntry,
};
use crate::platform::HostDeviceName;
use crate::storage::{EntryKind, LocalEntry, SnapshotPath, VaultTextMerge};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::de::IgnoredAny;
use std::collections::BTreeSet;
use std::path::Path;
use std::str;
use std::task::Waker;
use vmux_ecs::time::{CivilDateTime, FileTimestamp, Local, WallClock};
use vmux_ecs::{JobWake, OperationTarget, TaskPoll};

pub(super) struct ResolutionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Merge,
    Label,
    Readiness,
    Allocate,
}

impl Plugin for ResolutionPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Merge, Step::Label, Step::Readiness, Step::Allocate)
                .chain()
                .in_set(ReconcilePhase::Resolution),
        )
        .add_systems(
            Update,
            (
                (submit_text_merge, drain_text_merge)
                    .chain()
                    .in_set(Step::Merge),
                (request_conflict_label, drain_conflict_label)
                    .chain()
                    .in_set(Step::Label),
                sync_merge_readiness.in_set(Step::Readiness),
                allocate_conflict_copies.in_set(Step::Allocate),
            ),
        );
    }
}

fn submit_text_merge(
    entries: Query<
        (
            Entity,
            &OperationTarget,
            &BaselineFile,
            &CapturedLocal,
            &RemoteFile,
            Has<PendingUnionTextMerge>,
        ),
        (
            With<ReconcileEntry>,
            Or<(With<PendingUnionTextMerge>, With<PendingLocalTextMerge>)>,
        ),
    >,
    sessions: Query<&VaultWake, MergingReconcileSession>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, target, baseline, local, remote, union_strategy) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(PendingUnionTextMerge, PendingLocalTextMerge)>();
        let (Some(local_entry), Some(remote_entry)) = (&local.0, &remote.0) else {
            commands.entity(entity).insert(OpaqueConflict);
            continue;
        };
        let baseline_bytes = baseline
            .0
            .as_ref()
            .filter(|entry| entry.kind == EntryKind::File)
            .map(|entry| entry.data.clone())
            .unwrap_or_default();
        let local_bytes = local_entry.data.clone();
        let remote_bytes = remote_entry.data.clone();
        let flag = if union_strategy { "--union" } else { "--ours" };
        let task = TextMergeTask::from((wake, job_wake.as_deref(), move || {
            Vec::<u8>::try_from(VaultTextMerge {
                baseline: &baseline_bytes,
                local: &local_bytes,
                remote: &remote_bytes,
                flag,
            })
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_text_merge(
    mut tasks_query: Query<(
        Entity,
        &OperationTarget,
        &CapturedLocal,
        Has<RequireValidRon>,
        &mut TextMergeTask,
    )>,
    sessions: Query<(&VaultWake, Has<ReconcileCanceling>), With<ReconcileSession>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, target, local, require_ron, mut task) in &mut tasks_query {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(TextMergeTask, RequireValidRon)>();
        let Ok((wake, canceling)) = sessions.get(target.entity()) else {
            continue;
        };
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(bytes) => {
                let valid = !require_ron
                    || str::from_utf8(&bytes)
                        .ok()
                        .is_some_and(|s| ron::from_str::<IgnoredAny>(s).is_ok());
                if valid && let Some(local_entry) = &local.0 {
                    commands.entity(entity).insert((
                        ProposedMutation(Some(LocalEntry::from((local_entry, bytes)))),
                        AutomaticMerge,
                    ));
                } else {
                    commands.entity(entity).insert(OpaqueConflict);
                }
            }
            Err(error) => {
                commands
                    .entity(target.entity())
                    .remove::<ReconcileMerging>()
                    .insert(ReconcileDone(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

impl From<HostDeviceName> for ConflictLabel {
    fn from(host: HostDeviceName) -> Self {
        let device = host.0.unwrap_or_else(|| "device".to_string());
        let cleaned = device
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '-'
                }
            })
            .collect::<String>();
        let trimmed = cleaned.trim_matches('-');
        let label_host = if trimmed.is_empty() {
            "device"
        } else {
            trimmed
        };
        Self(format!(
            "{} {}",
            label_host,
            FileTimestamp(CivilDateTime::from(Local(WallClock)))
        ))
    }
}

fn request_conflict_label(
    sessions: Populated<
        (Entity, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            Without<ConflictLabel>,
            Without<HostnameTask>,
        ),
    >,
    conflicts: Query<&OperationTarget, (With<ReconcileEntry>, With<OpaqueConflict>)>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (session, wake) in &sessions {
        let has_conflict = conflicts.iter().any(|target| target.entity() == session);
        if !has_conflict {
            continue;
        }
        let task = HostnameTask::from((wake, job_wake.as_deref(), || {
            ConflictLabel::from(HostDeviceName::from(())).0
        }));
        commands.entity(session).insert(task);
    }
}

fn drain_conflict_label(
    mut sessions: Populated<(Entity, &VaultWake, &mut HostnameTask), With<ReconcileSession>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (session, wake, mut task) in &mut sessions {
        let Some(label) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(session)
            .remove::<HostnameTask>()
            .insert(ConflictLabel(label));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn sync_merge_readiness(
    sessions: Populated<
        (Entity, Has<ReconcileMergeReady>),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            Without<ReconcileCanceling>,
        ),
    >,
    pending_entries: Query<
        &OperationTarget,
        (
            With<ReconcileEntry>,
            Or<(
                With<UnclassifiedEntry>,
                With<PendingRonMerge>,
                With<PendingTomlMerge>,
                With<PendingJsonMerge>,
                With<PendingUnionTextMerge>,
                With<PendingLocalTextMerge>,
                With<TextMergeTask>,
            )>,
        ),
    >,
    entries: Query<(Entity, &OperationTarget), With<ReconcileEntry>>,
    fields: Query<&OperationTarget, Or<(With<RonField>, With<TomlField>, With<JsonField>)>>,
    mut commands: Commands,
) {
    for (session, is_ready) in &sessions {
        let mut has_pending = pending_entries
            .iter()
            .any(|target| target.entity() == session);
        if !has_pending {
            let session_entries: BTreeSet<Entity> = entries
                .iter()
                .filter(|(_, target)| target.entity() == session)
                .map(|(entity, _)| entity)
                .collect();
            has_pending = fields
                .iter()
                .any(|target| session_entries.contains(&target.entity()));
        }
        if !has_pending && !is_ready {
            commands.entity(session).insert(ReconcileMergeReady);
        } else if has_pending && is_ready {
            commands.entity(session).remove::<ReconcileMergeReady>();
        }
    }
}

fn allocate_conflict_copies(
    sessions: Populated<
        (Entity, &ConflictLabel, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            With<ReconcileMergeReady>,
            Without<ReconcileCanceling>,
        ),
    >,
    all_paths: Query<(&OperationTarget, &RelativePath), With<ReconcileEntry>>,
    conflict_entries: Query<
        (
            Entity,
            &OperationTarget,
            &RelativePath,
            &CapturedLocal,
            &RemoteFile,
        ),
        (With<ReconcileEntry>, With<OpaqueConflict>),
    >,
    mut commands: Commands,
) {
    for (session, label, wake) in &sessions {
        let mut occupied: BTreeSet<String> = all_paths
            .iter()
            .filter(|(target, _)| target.entity() == session)
            .map(|(_, path)| path.0.clone())
            .collect();
        let mut conflicts: Vec<(Entity, String, Option<LocalEntry>, Option<LocalEntry>)> =
            conflict_entries
                .iter()
                .filter(|(_, target, _, _, _)| target.entity() == session)
                .map(|(entity, _, path, local, remote)| {
                    (entity, path.0.clone(), local.0.clone(), remote.0.clone())
                })
                .collect();
        conflicts.sort_by(|left, right| left.1.cmp(&right.1));
        if conflicts.is_empty() {
            continue;
        }
        for (entry, path, local, remote) in conflicts {
            commands
                .entity(entry)
                .remove::<OpaqueConflict>()
                .insert(ProposedMutation(remote));
            let Some(local_entry) = local else {
                continue;
            };
            let source = Path::new(&path);
            let parent = source.parent().unwrap_or_else(|| Path::new(""));
            let stem = source
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("file");
            let extension = source.extension().and_then(|extension| extension.to_str());
            let mut allocated = Err("failed to allocate Vault conflict copy".to_string());
            for index in 1..=u16::MAX {
                let suffix = if index == 1 {
                    String::new()
                } else {
                    format!(" {index}")
                };
                let file_name = match extension {
                    Some(extension) => {
                        format!("{stem} (Conflicted copy {}){suffix}.{extension}", label.0)
                    }
                    None => format!("{stem} (Conflicted copy {}){suffix}", label.0),
                };
                let candidate = parent.join(file_name).to_string_lossy().replace('\\', "/");
                if let Err(error) = <()>::try_from(SnapshotPath(&candidate)) {
                    allocated = Err(error);
                    break;
                }
                if occupied.insert(candidate.clone()) {
                    allocated = Ok(candidate);
                    break;
                }
            }
            match allocated {
                Ok(copy_path) => {
                    commands.spawn((
                        ReconcileEntry,
                        OperationTarget::new(session),
                        RelativePath(copy_path),
                        BaselineFile(None),
                        CapturedLocal(None),
                        RemoteFile(None),
                        ProposedMutation(Some(local_entry)),
                        ConflictCopyEntry,
                    ));
                }
                Err(error) => {
                    commands
                        .entity(session)
                        .remove::<ReconcileMerging>()
                        .insert(ReconcileDone(Err(error)));
                    break;
                }
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
