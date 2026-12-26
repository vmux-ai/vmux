use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::super::reconcile::{
    ReconcileCounts, ReconcileDone, ReconcileInputs, ReconcileRetire, ReconcileRoot,
    ReconcileSession, ReconcileSpawning,
};
use super::{
    CollectFilesTask, LocalStateWriteTask, RecoveryUnlockMode, SnapshotLoadTask, SnapshotWriteTask,
    SyncActive, SyncAwaitReconcile, SyncBaseline, SyncCanceling, SyncCheckMergeBase,
    SyncCollectAfter, SyncCollectBefore, SyncDecodeRemote, SyncGitAdd, SyncGitTask, SyncKeyLoan,
    SyncLocalFiles, SyncManifest, SyncOutcome, SyncPersistBaseline, SyncPhase, SyncRemoteBranch,
    SyncRemoteFiles, SyncResetRemote, SyncWriteLocalState, SyncWriteSnapshot,
};
use crate::storage::{VaultGitExec, VaultLocalStateFile, VaultRepositoryPath, VaultSync};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct StagePlugin;

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_merge_base,
                drain_merge_base,
                submit_reset_remote,
                drain_reset_remote,
                submit_decode_remote,
                drain_decode_remote,
                submit_collect,
                drain_collect_before,
                adopt_reconcile,
                drain_persist_baseline,
                submit_collect,
                drain_collect_after,
                submit_write_snapshot,
                drain_write_snapshot,
            )
                .chain()
                .in_set(SyncPhase::Stage),
        );
    }
}

fn submit_merge_base(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncCheckMergeBase>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let args = vec!["merge-base".into(), "HEAD".into(), remote.0.clone()];
        let exec = VaultGitExec {
            dir: Some(storage.0.repository().to_path_buf()),
            args,
        };
        let task = GitProcessTask::from((wake, job_wake.as_deref(), exec));
        commands.entity(entity).insert(task);
    }
}

fn drain_merge_base(
    mut ops: Populated<SyncGitTask, With<SyncCheckMergeBase>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncCheckMergeBase)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        if result.is_ok_and(|outcome| outcome.success) {
            commands.entity(entity).insert(SyncResetRemote);
        } else {
            commands
                .entity(entity)
                .remove::<(RepoClaim, SyncKeyLoan)>()
                .insert(VaultOperationOutcome(Err(
                    "Vault remote has unrelated history".to_string(),
                )));
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_reset_remote(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncResetRemote>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let args = vec!["reset".into(), "--hard".into(), remote.0.clone()];
        let exec = VaultGitExec {
            dir: Some(storage.0.repository().to_path_buf()),
            args,
        };
        let task = GitProcessTask::from((wake, job_wake.as_deref(), exec));
        commands.entity(entity).insert(task);
    }
}

fn drain_reset_remote(
    mut ops: Populated<SyncGitTask, With<SyncResetRemote>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncResetRemote)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(SyncDecodeRemote);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_decode_remote(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncKeyLoan, &VaultWake),
        (
            With<SyncDecodeRemote>,
            Without<SnapshotLoadTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = SnapshotLoadTask::from((wake, job_wake.as_deref(), move || {
            VaultRepositoryPath::at(&repository)
                .load_encrypted_snapshot(&key)
                .map(|(_, files)| files)
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_decode_remote(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut SnapshotLoadTask,
        ),
        With<SyncDecodeRemote>,
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        let mut op = commands.entity(entity);
        op.remove::<(SnapshotLoadTask, SyncDecodeRemote)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(remote_files) => {
                op.insert((SyncRemoteFiles(remote_files), SyncCollectBefore));
            }
            Err(error) => {
                op.remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_collect(
    ops: Populated<
        VaultStorageWake,
        (
            Or<(With<SyncCollectBefore>, With<SyncCollectAfter>)>,
            Without<CollectFilesTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let root = storage.0.root().to_path_buf();
        let task = CollectFilesTask::from((wake, job_wake.as_deref(), move || {
            VaultSync(&root).collect()
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_collect_before(
    mut ops: Populated<
        (
            Entity,
            &AcceptedStorage,
            &SyncBaseline,
            &SyncRemoteFiles,
            &VaultWake,
            Has<SyncCanceling>,
            &mut CollectFilesTask,
        ),
        With<SyncCollectBefore>,
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, baseline, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, SyncCollectBefore)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(local) => {
                let inputs = ReconcileInputs {
                    baseline: baseline.0.clone(),
                    local,
                    remote: remote.0.clone(),
                };
                let op = vmux_ecs::OperationBundle::try_new("vault.reconcile").unwrap();
                let session = commands
                    .spawn((
                        op.running(),
                        vmux_ecs::OperationRetained,
                        vmux_ecs::OperationTarget::new(entity),
                        ReconcileSession,
                        ReconcileRoot(storage.0.root().to_path_buf()),
                        wake.clone(),
                        inputs,
                        ReconcileCounts::default(),
                        ReconcileSpawning,
                    ))
                    .id();
                commands.entity(entity).insert(SyncAwaitReconcile(session));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn adopt_reconcile(
    ops: Populated<(
        Entity,
        &AcceptedStorage,
        &SyncAwaitReconcile,
        &SyncRemoteFiles,
        Has<RecoveryUnlockMode>,
        &VaultWake,
        Has<SyncCanceling>,
    )>,
    sessions: Query<&ReconcileDone>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, wait, remote, recovery_unlock, wake, canceling) in &ops {
        let Ok(done) = sessions.get(wait.0) else {
            continue;
        };
        commands.entity(wait.0).insert(ReconcileRetire);
        commands.entity(entity).remove::<SyncAwaitReconcile>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match &done.0 {
            Ok(counts) if recovery_unlock => {
                commands
                    .entity(entity)
                    .insert((SyncOutcome(*counts), SyncWriteLocalState));
            }
            Ok(counts) => {
                let repository = storage.0.repository().to_path_buf();
                let files = remote.0.clone();
                let task = LocalStateWriteTask::from((wake, job_wake.as_deref(), move || {
                    VaultLocalStateFile(&repository).write_entries(&files)
                }));
                commands.entity(entity).insert((
                    SyncBaseline(remote.0.clone()),
                    SyncOutcome(*counts),
                    SyncPersistBaseline,
                    task,
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(SyncActive, RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error.clone())));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_persist_baseline(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut LocalStateWriteTask,
        ),
        With<SyncPersistBaseline>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(LocalStateWriteTask, SyncPersistBaseline)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(entity).insert(SyncCollectAfter);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_collect_after(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut CollectFilesTask,
        ),
        With<SyncCollectAfter>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, SyncCollectAfter)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(files) => {
                commands
                    .entity(entity)
                    .insert((SyncLocalFiles(files), SyncWriteSnapshot));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_write_snapshot(
    ops: Populated<
        (
            Entity,
            &AcceptedStorage,
            &SyncManifest,
            &SyncKeyLoan,
            &SyncLocalFiles,
            &SyncRemoteFiles,
            &VaultWake,
        ),
        (
            With<SyncWriteSnapshot>,
            Without<SnapshotWriteTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, manifest, loan, files, remote, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let (vault_id, key, files, remote) = (
            manifest.0.vault_id.clone(),
            Zeroizing::new(loan.key.to_vec()),
            files.0.clone(),
            remote.0.clone(),
        );
        let task = SnapshotWriteTask::from((wake, job_wake.as_deref(), move || {
            VaultRepositoryPath::at(&repository).write_encrypted_snapshot(
                &vault_id,
                &key,
                &files,
                Some(&remote),
            )
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_write_snapshot(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut SnapshotWriteTask,
        ),
        With<SyncWriteSnapshot>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(SnapshotWriteTask, SyncWriteSnapshot, SyncLocalFiles)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(entity).insert(SyncGitAdd);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
