use super::super::VaultOperationOutput;
use super::super::key::{AcceptedStorage, KeyCanceled};
use super::{
    BaselineReadTask, CollectFilesTask, LocalStateWriteTask, ManifestReadTask, PushAttempt,
    RecoveryCheckTask, RecoveryDecrypt, RecoveryDecryptTask, RecoveryStoreKey, RecoveryUnlockMode,
    SnapshotLoadTask, SnapshotWriteTask, SyncAcquireKey, SyncActive, SyncAwaitReconcile,
    SyncBranch, SyncCanceling, SyncCheckBranch, SyncCheckMergeBase, SyncCheckOrigin, SyncCheckRepo,
    SyncCollectAfter, SyncCollectBefore, SyncDecodeRemote, SyncFetch, SyncGitAdd, SyncGitCommit,
    SyncGitStatus, SyncKeyLoan, SyncKeyRequest, SyncListRemoteRefs, SyncLoadBaseline, SyncOutcome,
    SyncPendingClaim, SyncPersistBaseline, SyncPhase, SyncPush, SyncResetRemote,
    SyncResolveRemoteHead, SyncValidateLog, SyncValidateManifest, SyncValidity,
    SyncVerifyRemoteRef, SyncWriteLocalState, SyncWriteSnapshot,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationTarget, OperationTargetRevision, TaskPoll};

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
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncGitAdd>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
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
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncGitAdd)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_git_status(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncGitStatus>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["status".into(), "--porcelain".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_git_status(
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncGitStatus>,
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
            .remove::<(GitProcessTask, SyncGitStatus)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_git_commit(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncGitCommit>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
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
    mut ops: Query<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncGitCommit>,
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
            .remove::<(GitProcessTask, SyncGitCommit)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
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
    mut commands: Commands,
) {
    for (entity, storage, branch, wake) in &ops {
        let refspec = format!("refs/heads/{}", branch.0);
        let task = GitProcessTask::spawn(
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
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, target, accepted, canceled, loan, mut attempt, wake, canceling, mut task) in
        &mut ops
    {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, SyncPush)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_local_state(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<SyncWriteLocalState>,
            Without<LocalStateWriteTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let root = storage.0.root().to_path_buf();
        let repository = storage.0.repository().to_path_buf();
        commands
            .entity(entity)
            .insert(LocalStateWriteTask::spawn(wake, root, repository));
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
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, counts, recovery_unlock, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
