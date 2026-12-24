use super::super::process::{VaultTasks, VaultWake};
use super::{
    AutomaticMerge, BaselineFile, CapturedLocal, ConflictCopyEntry, ConflictLabel, HostnameTask,
    LocalTextMergeRequest, MergeProgress, OpaqueConflict, ProposedMutation, ReconcileCanceling,
    ReconcileDone, ReconcileEntry, ReconcileMerging, ReconcilePhase, ReconcileSession,
    RelativePath, RemoteFile, RequireValidRon, TextMergeTask, UnionTextMergeRequest,
};
use crate::platform::{Platform, VaultPlatform};
use crate::storage::{EntryKind, Hex, LocalEntry, SnapshotPath};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::collections::BTreeSet;
use std::io::Write;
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
    tasks: VaultTasks,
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
        let task = tasks.spawn(wake, move || {
            if std::str::from_utf8(&baseline_bytes).is_err()
                || std::str::from_utf8(&local_bytes).is_err()
                || std::str::from_utf8(&remote_bytes).is_err()
            {
                return Err("Vault text merge requires UTF-8 files".to_string());
            }
            let directory =
                std::env::temp_dir().join(format!("vmux-vault-merge-{}", Hex::random(8)?));
            vmux_path::SecurePath::ensure_private_dir(&directory)
                .map_err(|error| error.to_string())?;
            let baseline_path = directory.join("baseline");
            let local_path = directory.join("local");
            let remote_path = directory.join("remote");
            let result = (|| {
                for (path, bytes) in [
                    (&baseline_path, baseline_bytes.as_slice()),
                    (&local_path, local_bytes.as_slice()),
                    (&remote_path, remote_bytes.as_slice()),
                ] {
                    let mut options = std::fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    vmux_path::SecurePath::apply_private_create_mode(&mut options);
                    let mut file = options.open(path).map_err(|error| error.to_string())?;
                    file.write_all(bytes).map_err(|error| error.to_string())?;
                }
                let mut command = Command::new("git");
                vmux_job::process::GitEnv::scrub(&mut command);
                let output = command
                    .args(["merge-file", flag, "--stdout"])
                    .args([&local_path, &baseline_path, &remote_path])
                    .output()
                    .map_err(|error| format!("failed to merge Vault text: {error}"))?;
                if output.status.code().is_some_and(|code| code <= 127) {
                    Ok(output.stdout)
                } else {
                    Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
                }
            })();
            let _ = std::fs::remove_dir_all(directory);
            result
        });
        commands.entity(entity).insert(TextMergeTask(task));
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
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (entity, target, local, require_ron, mut task) in &mut tasks_query {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(TextMergeTask, RequireValidRon)>();
        let Ok((wake, canceling)) = sessions.get(target.entity()) else {
            continue;
        };
        if canceling {
            tasks.notify(wake);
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
        tasks.notify(wake);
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
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, wake) in &sessions {
        let has_conflict = conflicts.iter().any(|target| target.entity() == session);
        if !has_conflict {
            continue;
        }
        let task = tasks.spawn(wake, Platform::conflict_label);
        commands.entity(session).insert(HostnameTask(task));
    }
}

fn drain_conflict_label(
    mut sessions: Query<(Entity, &VaultWake, &mut HostnameTask), With<ReconcileSession>>,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, wake, mut task) in &mut sessions {
        let Some(label) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(session)
            .remove::<HostnameTask>()
            .insert(ConflictLabel(label));
        tasks.notify(wake);
    }
}

#[derive(SystemParam)]
struct ConflictCollector<'w, 's> {
    all_paths:
        Query<'w, 's, (&'static OperationTarget, &'static RelativePath), With<ReconcileEntry>>,
    conflict_entries: Query<
        'w,
        's,
        (
            Entity,
            &'static OperationTarget,
            &'static RelativePath,
            &'static CapturedLocal,
            &'static RemoteFile,
        ),
        (With<ReconcileEntry>, With<OpaqueConflict>),
    >,
}

impl ConflictCollector<'_, '_> {
    fn collect(
        &self,
        session: Entity,
    ) -> (
        BTreeSet<String>,
        Vec<(Entity, String, Option<LocalEntry>, Option<LocalEntry>)>,
    ) {
        let occupied = self
            .all_paths
            .iter()
            .filter(|(target, _)| target.entity() == session)
            .map(|(_, path)| path.0.clone())
            .collect();
        let mut conflicts: Vec<_> = self
            .conflict_entries
            .iter()
            .filter(|(_, target, _, _, _)| target.entity() == session)
            .map(|(entity, _, path, local, remote)| {
                (entity, path.0.clone(), local.0.clone(), remote.0.clone())
            })
            .collect();
        conflicts.sort_by(|left, right| left.1.cmp(&right.1));
        (occupied, conflicts)
    }

    fn allocate_path(
        label: &str,
        path: &str,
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
    collector: ConflictCollector,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (session, label, wake) in &sessions {
        if progress.has_pending(session) {
            continue;
        }
        let (mut occupied, conflicts) = collector.collect(session);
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
            match ConflictCollector::allocate_path(&label.0, &path, &mut occupied) {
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
        tasks.notify(wake);
    }
}
