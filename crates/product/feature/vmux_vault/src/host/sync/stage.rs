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
use crate::storage::{
    LocalEntry, RemoteManifest, VaultGitExec, VaultLocalStateFile, VaultRepositoryPath, VaultSync,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct StagePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Reset,
    Decode,
    Reconcile,
    Snapshot,
}

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Reset, Step::Decode, Step::Reconcile, Step::Snapshot)
                .chain()
                .in_set(SyncPhase::Stage),
        )
        .add_systems(
            Update,
            (
                (
                    submit_merge_base,
                    drain_merge_base,
                    submit_reset_remote,
                    drain_reset_remote,
                )
                    .chain()
                    .in_set(Step::Reset),
                (submit_decode_remote, drain_decode_remote)
                    .chain()
                    .in_set(Step::Decode),
                (
                    submit_collect,
                    drain_collect_before,
                    adopt_reconcile,
                    drain_persist_baseline,
                )
                    .chain()
                    .in_set(Step::Reconcile),
                (
                    submit_collect,
                    drain_collect_after,
                    submit_write_snapshot,
                    drain_write_snapshot,
                )
                    .chain()
                    .in_set(Step::Snapshot),
            ),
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
        commands.entity(entity).insert(GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["merge-base".into(), "HEAD".into(), remote.0.clone()],
            },
        )));
    }
}

fn drain_merge_base(
    mut ops: Populated<SyncGitTask, With<SyncCheckMergeBase>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut op.task.0) else {
            continue;
        };
        let mut cmd = commands.entity(op.entity);
        cmd.remove::<(GitProcessTask, SyncCheckMergeBase)>();
        if !op.canceling {
            if result.is_ok_and(|outcome| outcome.success) {
                cmd.insert(SyncResetRemote);
            } else {
                cmd.remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(
                        "Vault remote has unrelated history".to_string(),
                    )));
            }
        }
        op.wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        commands.entity(entity).insert(GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["reset".into(), "--hard".into(), remote.0.clone()],
            },
        )));
    }
}

fn drain_reset_remote(
    mut ops: Populated<SyncGitTask, With<SyncResetRemote>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for mut op in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut op.task.0) else {
            continue;
        };
        let mut cmd = commands.entity(op.entity);
        cmd.remove::<(GitProcessTask, SyncResetRemote)>();
        if !op.canceling {
            match result.and_then(ProcessOutcome::text) {
                Ok(_) => {
                    cmd.insert(SyncDecodeRemote);
                }
                Err(error) => {
                    cmd.remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
            }
        }
        op.wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        commands.entity(entity).insert(SnapshotLoadTask::from((
            wake,
            job_wake.as_deref(),
            move || {
                let mut files = BTreeMap::new();
                RemoteManifest::try_from((
                    &VaultRepositoryPath::at(&repository),
                    key.as_slice(),
                    &mut files,
                ))?;
                Ok(files)
            },
        )));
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
        if !canceling {
            match result {
                Ok(remote_files) => {
                    op.insert((SyncRemoteFiles(remote_files), SyncCollectBefore));
                }
                Err(error) => {
                    op.remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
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
        let root = op.storage.0.root().to_path_buf();
        commands.entity(op.entity).insert(CollectFilesTask::from((
            op.wake,
            job_wake.as_deref(),
            move || BTreeMap::<String, LocalEntry>::try_from(VaultSync(&root)),
        )));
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
        if !canceling {
            match result {
                Ok(local) => {
                    let session = commands
                        .spawn((
                            vmux_ecs::OperationBundle::named("vault.reconcile").running(),
                            vmux_ecs::OperationRetained,
                            vmux_ecs::OperationTarget::new(entity),
                            ReconcileSession,
                            ReconcileRoot(storage.0.root().to_path_buf()),
                            wake.clone(),
                            ReconcileInputs {
                                baseline: baseline.0.clone(),
                                local,
                                remote: remote.0.clone(),
                            },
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
        let mut op = commands.entity(entity);
        op.remove::<SyncAwaitReconcile>();
        if !canceling {
            match &done.0 {
                Ok(counts) if recovery_unlock => {
                    op.insert((SyncOutcome(*counts), SyncWriteLocalState));
                }
                Ok(counts) => {
                    let repository = storage.0.repository().to_path_buf();
                    let files = remote.0.clone();
                    let task = LocalStateWriteTask::from((wake, job_wake.as_deref(), move || {
                        <()>::try_from(VaultLocalStateFile(&repository, &files))
                    }));
                    op.insert((
                        SyncBaseline(remote.0.clone()),
                        SyncOutcome(*counts),
                        SyncPersistBaseline,
                        task,
                    ));
                }
                Err(error) => {
                    op.remove::<(SyncActive, RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error.clone())));
                }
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
        let mut op = commands.entity(entity);
        op.remove::<(LocalStateWriteTask, SyncPersistBaseline)>();
        if !canceling {
            match result {
                Ok(()) => {
                    op.insert(SyncCollectAfter);
                }
                Err(error) => {
                    op.remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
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
        let mut op = commands.entity(entity);
        op.remove::<(CollectFilesTask, SyncCollectAfter)>();
        if !canceling {
            match result {
                Ok(files) => {
                    op.insert((SyncLocalFiles(files), SyncWriteSnapshot));
                }
                Err(error) => {
                    op.remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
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
        commands.entity(entity).insert(SnapshotWriteTask::from((
            wake,
            job_wake.as_deref(),
            move || {
                VaultRepositoryPath::try_from((
                    &VaultRepositoryPath::at(&repository),
                    vault_id.as_str(),
                    key.as_slice(),
                    &files,
                    Some(&remote),
                ))
                .map(|_| ())
            },
        )));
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
        let mut op = commands.entity(entity);
        op.remove::<(SnapshotWriteTask, SyncWriteSnapshot, SyncLocalFiles)>();
        if !canceling {
            match result {
                Ok(()) => {
                    op.insert(SyncGitAdd);
                }
                Err(error) => {
                    op.remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
