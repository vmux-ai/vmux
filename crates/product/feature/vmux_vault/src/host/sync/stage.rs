use super::super::key::AcceptedStorage;
use super::super::reconcile::{ReconcileDone, ReconcileInputs, ReconcileLauncher, ReconcileRetire};
use super::{
    CollectFilesTask, LocalStateWriteTask, RecoveryUnlockMode, SnapshotLoadTask, SnapshotWriteTask,
    SyncActive, SyncAwaitReconcile, SyncBaseline, SyncCanceling, SyncCheckMergeBase,
    SyncCollectAfter, SyncCollectBefore, SyncDecodeRemote, SyncGitAdd, SyncKeyLoan, SyncLocalFiles,
    SyncManifest, SyncOutcome, SyncPersistBaseline, SyncPhase, SyncRemoteBranch, SyncRemoteFiles,
    SyncResetRemote, SyncWriteLocalState, SyncWriteSnapshot,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake, VaultWakeHandle,
};
use crate::storage::{VaultLocalStateFile, VaultRepositoryPath};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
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
                submit_collect_before,
                drain_collect_before,
                adopt_reconcile,
                drain_persist_baseline,
                submit_collect_after,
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
    ops: Query<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncCheckMergeBase>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["merge-base".into(), "HEAD".into(), remote.0.clone()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_merge_base(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncCheckMergeBase>,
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
            .remove::<(GitProcessTask, SyncCheckMergeBase)>();
        if canceling {
            VaultWakeHandle(wake).notify();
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
        VaultWakeHandle(wake).notify();
    }
}

fn submit_reset_remote(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncRemoteBranch, &VaultWake),
        (
            With<SyncResetRemote>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["reset".into(), "--hard".into(), remote.0.clone()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_reset_remote(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncResetRemote>,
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
            .remove::<(GitProcessTask, SyncResetRemote)>();
        if canceling {
            VaultWakeHandle(wake).notify();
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
        VaultWakeHandle(wake).notify();
    }
}

fn submit_decode_remote(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncKeyLoan, &VaultWake),
        (
            With<SyncDecodeRemote>,
            Without<SnapshotLoadTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = VaultWakeHandle(wake).spawn(move || {
            VaultRepositoryPath::at(&repository)
                .load_encrypted_snapshot(&key)
                .map(|(_, files)| files)
        });
        commands.entity(entity).insert(SnapshotLoadTask(task));
    }
}

fn drain_decode_remote(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<SyncCanceling>,
            &mut SnapshotLoadTask,
        ),
        With<SyncDecodeRemote>,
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
            .remove::<(SnapshotLoadTask, SyncDecodeRemote)>();
        if canceling {
            VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(remote_files) => {
                commands
                    .entity(entity)
                    .insert((SyncRemoteFiles(remote_files), SyncCollectBefore));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        VaultWakeHandle(wake).notify();
    }
}

fn submit_collect_before(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncCollectBefore>,
            Without<CollectFilesTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let root = storage.0.root().to_path_buf();
        commands
            .entity(entity)
            .insert(CollectFilesTask::spawn(wake, root));
    }
}

fn drain_collect_before(
    mut ops: Query<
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
    mut reconcile: ReconcileLauncher,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, storage, baseline, remote, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, SyncCollectBefore)>();
        if canceling {
            VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(local) => {
                let session = reconcile.spawn(
                    entity,
                    storage.0.root().to_path_buf(),
                    wake.clone(),
                    ReconcileInputs {
                        baseline: baseline.0.clone(),
                        local,
                        remote: remote.0.clone(),
                    },
                );
                commands.entity(entity).insert(SyncAwaitReconcile(session));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        VaultWakeHandle(wake).notify();
    }
}

fn adopt_reconcile(
    ops: Query<(
        Entity,
        &AcceptedStorage,
        &SyncAwaitReconcile,
        &SyncRemoteFiles,
        Has<RecoveryUnlockMode>,
        &VaultWake,
        Has<SyncCanceling>,
    )>,
    sessions: Query<&ReconcileDone>,
    mut commands: Commands,
) {
    for (entity, storage, wait, remote, recovery_unlock, wake, canceling) in &ops {
        let Ok(done) = sessions.get(wait.0) else {
            continue;
        };
        commands.entity(wait.0).insert(ReconcileRetire);
        commands.entity(entity).remove::<SyncAwaitReconcile>();
        if canceling {
            VaultWakeHandle(wake).notify();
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
                let task = VaultWakeHandle(wake)
                    .spawn(move || VaultLocalStateFile(&repository).write_entries(&files));
                commands.entity(entity).insert((
                    SyncBaseline(remote.0.clone()),
                    SyncOutcome(*counts),
                    SyncPersistBaseline,
                    LocalStateWriteTask(task),
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(SyncActive, RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error.clone())));
            }
        }
        VaultWakeHandle(wake).notify();
    }
}

fn drain_persist_baseline(
    mut ops: Query<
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
            VaultWakeHandle(wake).notify();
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
        VaultWakeHandle(wake).notify();
    }
}

fn submit_collect_after(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncCollectAfter>,
            Without<CollectFilesTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let root = storage.0.root().to_path_buf();
        commands
            .entity(entity)
            .insert(CollectFilesTask::spawn(wake, root));
    }
}

fn drain_collect_after(
    mut ops: Query<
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
            VaultWakeHandle(wake).notify();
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
        VaultWakeHandle(wake).notify();
    }
}

fn submit_write_snapshot(
    ops: Query<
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
    mut commands: Commands,
) {
    for (entity, storage, manifest, loan, files, remote, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let vault_id = manifest.0.vault_id.clone();
        let key = Zeroizing::new(loan.key.to_vec());
        let files = files.0.clone();
        let remote = remote.0.clone();
        commands.entity(entity).insert(SnapshotWriteTask::spawn(
            wake, repository, vault_id, key, files, remote,
        ));
    }
}

fn drain_write_snapshot(
    mut ops: Query<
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
            VaultWakeHandle(wake).notify();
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
        VaultWakeHandle(wake).notify();
    }
}
