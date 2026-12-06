use super::{
    AutomaticMerge, BaselineFile, CapturedLocal, ConflictCopyEntry, ConflictLabel, HostnameTask,
    LocalTextMergeRequest, MergeProgress, OpaqueConflict, ProposedMutation, ReconcileCanceling,
    ReconcileDone, ReconcileEntry, ReconcileMerging, ReconcilePhase, ReconcileSession,
    RelativePath, RemoteFile, RequireValidRon, TextMergeTask, UnionTextMergeRequest,
};
use crate::driver::reconcile::ReconcileIo;
use crate::driver::vault::VaultWake;
use crate::storage::{EntryKind, LocalEntry, SnapshotPath};
use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use vmux_ecs::OperationTarget;

pub(super) struct ResolutionPlugin;

impl Plugin for ResolutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_text_merge,
                drain_text_merge,
                request_conflict_label,
                drain_conflict_label,
                allocate_conflict_copies,
            )
                .chain()
                .in_set(ReconcilePhase::Resolution),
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
            Has<UnionTextMergeRequest>,
        ),
        (
            With<ReconcileEntry>,
            Or<(With<UnionTextMergeRequest>, With<LocalTextMergeRequest>)>,
        ),
    >,
    sessions: Query<&VaultWake, (With<ReconcileSession>, With<ReconcileMerging>)>,
    mut commands: Commands,
) {
    for (entity, target, baseline, local, remote, union_strategy) in &entries {
        let Ok(wake) = sessions.get(target.entity()) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(UnionTextMergeRequest, LocalTextMergeRequest)>();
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
        let task = wake
            .spawn(move || TextMergeTask::run(&baseline_bytes, &local_bytes, &remote_bytes, flag));
        commands.entity(entity).insert(TextMergeTask(task));
    }
}

impl TextMergeTask {
    fn run(
        baseline: &[u8],
        local: &[u8],
        remote: &[u8],
        strategy_flag: &str,
    ) -> Result<Vec<u8>, String> {
        ReconcileIo::merge_text(baseline, local, remote, strategy_flag)
    }
}

fn drain_text_merge(
    mut tasks: Query<(
        Entity,
        &OperationTarget,
        &CapturedLocal,
        Has<RequireValidRon>,
        &mut TextMergeTask,
    )>,
    sessions: Query<(&VaultWake, Has<ReconcileCanceling>), With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (entity, target, local, require_ron, mut task) in &mut tasks {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(TextMergeTask, RequireValidRon)>();
        let Ok((wake, canceling)) = sessions.get(target.entity()) else {
            continue;
        };
        if canceling {
            wake.notify();
            continue;
        }
        match result {
            Ok(bytes) => {
                let valid = !require_ron
                    || std::str::from_utf8(&bytes)
                        .ok()
                        .is_some_and(|s| ron::from_str::<serde::de::IgnoredAny>(s).is_ok());
                if valid && let Some(local_entry) = &local.0 {
                    commands.entity(entity).insert((
                        ProposedMutation(Some(local_entry.with_data(bytes))),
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
        wake.notify();
    }
}

fn request_conflict_label(
    sessions: Query<
        (Entity, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
            Without<ConflictLabel>,
            Without<HostnameTask>,
        ),
    >,
    conflicts: Query<&OperationTarget, (With<ReconcileEntry>, With<OpaqueConflict>)>,
    mut commands: Commands,
) {
    for (session, wake) in &sessions {
        let has_conflict = conflicts.iter().any(|target| target.entity() == session);
        if !has_conflict {
            continue;
        }
        let task = wake.spawn(HostnameTask::observe);
        commands.entity(session).insert(HostnameTask(task));
    }
}

impl HostnameTask {
    fn observe() -> String {
        let device = Command::new("/bin/hostname")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|device| !device.is_empty())
            .unwrap_or_else(|| "device".to_string());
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
        format!(
            "{} {}",
            label_host,
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S")
        )
    }
}

fn drain_conflict_label(
    mut sessions: Query<(Entity, &VaultWake, &mut HostnameTask), With<ReconcileSession>>,
    mut commands: Commands,
) {
    for (session, wake, mut task) in &mut sessions {
        let Some(label) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(session)
            .remove::<HostnameTask>()
            .insert(ConflictLabel(label));
        wake.notify();
    }
}

fn allocate_conflict_copies(
    progress: MergeProgress,
    sessions: Query<
        (Entity, &ConflictLabel, &VaultWake),
        (
            With<ReconcileSession>,
            With<ReconcileMerging>,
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
        if progress.has_pending(session) {
            continue;
        }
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
        if conflicts.is_empty() {
            continue;
        }
        conflicts.sort_by(|left, right| left.1.cmp(&right.1));
        for (entry, path, local, remote) in conflicts {
            commands
                .entity(entry)
                .remove::<OpaqueConflict>()
                .insert(ProposedMutation(remote));
            let Some(local_entry) = local else {
                continue;
            };
            match ConflictLabel::allocate_path(&path, &label.0, &mut occupied) {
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
        wake.notify();
    }
}

impl ConflictLabel {
    fn allocate_path(
        path: &str,
        label: &str,
        occupied: &mut BTreeSet<String>,
    ) -> Result<String, String> {
        let path = Path::new(path);
        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("file");
        let extension = path.extension().and_then(|extension| extension.to_str());
        for index in 1..=u16::MAX {
            let suffix = if index == 1 {
                String::new()
            } else {
                format!(" {index}")
            };
            let file_name = match extension {
                Some(extension) => format!("{stem} (Conflicted copy {label}){suffix}.{extension}"),
                None => format!("{stem} (Conflicted copy {label}){suffix}"),
            };
            let candidate = parent.join(file_name).to_string_lossy().replace('\\', "/");
            SnapshotPath(&candidate).validate()?;
            if occupied.insert(candidate.clone()) {
                return Ok(candidate);
            }
        }
        Err("failed to allocate Vault conflict copy".to_string())
    }
}
