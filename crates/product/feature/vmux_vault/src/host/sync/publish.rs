use super::super::VaultOperationOutput;
use super::super::key::{AcceptedStorage, KeyCanceled};
use super::super::process::{
    GitProcessTask, GitProcesses, ProcessOutcome, RepoClaim, VaultOperationOutcome,
    VaultStorageWake, VaultTasks, VaultWake,
};
use super::{
    BaselineReadTask, CollectFilesTask, LocalStateWriteTask, ManifestReadTask, PushAttempt,
    RecoveryCheckTask, RecoveryDecrypt, RecoveryDecryptTask, RecoveryStoreKey, RecoveryUnlockMode,
    SnapshotLoadTask, SnapshotWriteTask, SyncAcquireKey, SyncActive, SyncAwaitReconcile,
    SyncBranch, SyncCanceling, SyncCheckBranch, SyncCheckMergeBase, SyncCheckOrigin, SyncCheckRepo,
    SyncCollectAfter, SyncCollectBefore, SyncDecodeRemote, SyncFetch, SyncGitAdd, SyncGitCommit,
    SyncGitStatus, SyncGitTask, SyncKeyLoan, SyncKeyRequest, SyncListRemoteRefs, SyncLoadBaseline,
    SyncOutcome, SyncPendingClaim, SyncPersistBaseline, SyncPhase, SyncPush, SyncResetRemote,
    SyncResolveRemoteHead, SyncValidateLog, SyncValidateManifest, SyncValidity,
    SyncVerifyRemoteRef, SyncWriteLocalState, SyncWriteSnapshot,
};
use crate::storage::VaultLocalState;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationTarget, OperationTargetRevision};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_git_add,
                drain_git_add,
                submit_git_status,
                drain_git_status,
                submit_git_commit,
                drain_git_commit,
                submit_push,
                drain_push,
                submit_local_state,
                drain_local_state,
                finish_canceled,
            )
                .chain()
                .in_set(SyncPhase::Publish),
        );
    }
}

fn submit_git_add(
    ops: Query<
        VaultStorageWake,
        (
            With<SyncGitAdd>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    git: GitProcesses,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = git.spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["add".into(), "--all".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_add(
    mut ops: Query<(Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask), With<SyncGitAdd>>,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncGitAdd)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(SyncGitStatus);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn submit_git_status(
    ops: Query<
        VaultStorageWake,
        (
            With<SyncGitStatus>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    git: GitProcesses,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = git.spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["status".into(), "--porcelain".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_status(
    mut ops: Query<SyncGitTask, With<SyncGitStatus>>,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncGitStatus)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(status) if status.is_empty() => {
                commands.entity(entity).insert(SyncPush);
            }
            Ok(_) => {
                commands.entity(entity).insert(SyncGitCommit);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn submit_git_commit(
    ops: Query<
        VaultStorageWake,
        (
            With<SyncGitCommit>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    git: GitProcesses,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = git.spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "-c".into(),
                "commit.gpgSign=false".into(),
                "commit".into(),
                "-m".into(),
                "Sync vmux Vault".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_commit(
    mut ops: Query<SyncGitTask, With<SyncGitCommit>>,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for mut op in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncGitCommit)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(SyncPush);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn submit_push(
    ops: Query<
        (Entity, &AcceptedStorage, &SyncBranch, &VaultWake),
        (
            With<SyncPush>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    git: GitProcesses,
    mut commands: Commands,
) {
    for (entity, storage, branch, wake) in &ops {
        let refspec = format!("refs/heads/{}", branch.0);
        let task = git.spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "push".into(),
                "-u".into(),
                "--".into(),
                "origin".into(),
                refspec,
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_push(
    validity: SyncValidity,
    mut ops: Query<
        (
            Entity,
            &OperationTarget,
            &OperationTargetRevision,
            Option<&KeyCanceled>,
            Option<&SyncKeyLoan>,
            &mut PushAttempt,
            &VaultWake,
            Has<SyncCanceling>,
            &mut GitProcessTask,
        ),
        With<SyncPush>,
    >,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (entity, target, accepted, canceled, loan, mut attempt, wake, canceling, mut task) in
        &mut ops
    {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncPush)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result {
            Ok(outcome) if outcome.success => {
                commands.entity(entity).insert(SyncWriteLocalState);
            }
            Ok(outcome) if outcome.is_remote_change_refusal() => {
                if attempt.0 < 2 {
                    if !validity.valid(target, accepted, canceled, loan) {
                        commands.entity(entity).insert(SyncCanceling);
                    } else {
                        attempt.0 += 1;
                        commands.entity(entity).insert(SyncFetch);
                    }
                } else {
                    commands
                        .entity(entity)
                        .remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(
                            "Vault remote kept changing during sync".to_string(),
                        )));
                }
            }
            Ok(outcome) => {
                let error = outcome
                    .text()
                    .err()
                    .unwrap_or_else(|| "Vault push failed".to_string());
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(RepoClaim, SyncKeyLoan)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        tasks.notify(wake);
    }
}

fn submit_local_state(
    ops: Query<
        VaultStorageWake,
        (
            With<SyncWriteLocalState>,
            Without<LocalStateWriteTask>,
            Without<SyncCanceling>,
        ),
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let root = storage.0.root().to_path_buf();
        let repository = storage.0.repository().to_path_buf();
        let task = tasks.spawn(wake, move || VaultLocalState(&repository).write(&root));
        commands.entity(entity).insert(LocalStateWriteTask(task));
    }
}

fn drain_local_state(
    mut ops: Query<
        (
            Entity,
            Option<&SyncOutcome>,
            Has<RecoveryUnlockMode>,
            &VaultWake,
            Has<SyncCanceling>,
            &mut LocalStateWriteTask,
        ),
        With<SyncWriteLocalState>,
    >,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (entity, counts, recovery_unlock, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<(
            LocalStateWriteTask,
            SyncWriteLocalState,
            SyncActive,
            RepoClaim,
            SyncKeyLoan,
        )>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        let outcome = match result {
            Ok(()) => {
                let message = if recovery_unlock {
                    "Vault unlocked".to_string()
                } else {
                    counts.map_or_else(
                        || "Vault synced".to_string(),
                        |counts| String::from(counts.0),
                    )
                };
                Ok(VaultOperationOutput::message(message))
            }
            Err(error) => Err(error),
        };
        commands
            .entity(entity)
            .insert(VaultOperationOutcome(outcome));
        tasks.notify(wake);
    }
}

fn finish_canceled(
    ops: Query<
        (Entity, &VaultWake),
        (
            With<SyncCanceling>,
            Without<RecoveryDecryptTask>,
            Without<ManifestReadTask>,
            Without<GitProcessTask>,
            Without<SyncKeyRequest>,
            Without<RecoveryCheckTask>,
            Without<BaselineReadTask>,
            Without<SnapshotLoadTask>,
            Without<CollectFilesTask>,
            Without<SyncAwaitReconcile>,
            Without<SnapshotWriteTask>,
            Without<LocalStateWriteTask>,
            Without<VaultOperationOutcome>,
        ),
    >,
    tasks: VaultTasks,
    mut commands: Commands,
) {
    for (entity, wake) in &ops {
        commands
            .entity(entity)
            .remove::<(
                SyncActive,
                SyncCanceling,
                SyncPendingClaim,
                RecoveryDecrypt,
                RecoveryStoreKey,
                SyncCheckRepo,
                SyncCheckOrigin,
                SyncCheckBranch,
                SyncAcquireKey,
                SyncLoadBaseline,
                SyncFetch,
                SyncResolveRemoteHead,
            )>()
            .remove::<(
                SyncVerifyRemoteRef,
                SyncListRemoteRefs,
                SyncValidateLog,
                SyncValidateManifest,
                SyncCheckMergeBase,
                SyncResetRemote,
                SyncDecodeRemote,
                SyncCollectBefore,
                SyncCollectAfter,
                SyncWriteSnapshot,
                SyncGitAdd,
                SyncGitStatus,
            )>()
            .remove::<(
                SyncGitCommit,
                SyncPersistBaseline,
                SyncPush,
                SyncWriteLocalState,
                RepoClaim,
                SyncKeyLoan,
            )>()
            .insert(VaultOperationOutcome(
                Err("Vault sync canceled".to_string()),
            ));
        tasks.notify(wake);
    }
}
