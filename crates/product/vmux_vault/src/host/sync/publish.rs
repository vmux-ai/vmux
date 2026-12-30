use super::super::VaultOperationOutput;
use super::super::key::{AcceptedStorage, KeyCanceled, KeyNamespace, VaultKey, VaultNamespace};
use super::super::process::{
    GitProcessTask, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    BaselineReadTask, CollectFilesTask, LocalStateWriteTask, ManifestReadTask, PushAttempt,
    RecoveryCheckTask, RecoveryDecrypt, RecoveryDecryptTask, RecoveryStoreKey, RecoveryUnlockMode,
    SnapshotLoadTask, SnapshotWriteTask, SyncAcquireKey, SyncActive, SyncAwaitReconcile,
    SyncBranch, SyncCanceling, SyncCheckBranch, SyncCheckMergeBase, SyncCheckOrigin, SyncCheckRepo,
    SyncCollectAfter, SyncCollectBefore, SyncDecodeRemote, SyncFetch, SyncGitAdd, SyncGitCommit,
    SyncGitStatus, SyncGitTask, SyncKeyLoan, SyncKeyPending, SyncListRemoteRefs, SyncLoadBaseline,
    SyncOutcome, SyncPendingClaim, SyncPersistBaseline, SyncPhase, SyncPush, SyncResetRemote,
    SyncResolveRemoteHead, SyncValidateLog, SyncValidateManifest, SyncVerifyRemoteRef,
    SyncWriteLocalState, SyncWriteSnapshot,
};
use crate::storage::{LocalEntry, VaultGitExec, VaultLocalStateFile, VaultSync};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::task::Waker;
use vmux_ecs::{Generation, JobWake, OperationTarget, OperationTargetRevision, TaskPoll};

pub(super) struct PublishPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Stage,
    Push,
    Finalize,
}

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Stage, Step::Push, Step::Finalize)
                .chain()
                .in_set(SyncPhase::Publish),
        )
        .add_systems(
            Update,
            (
                (
                    submit_git_add,
                    drain_git_add,
                    submit_git_status,
                    drain_git_status,
                )
                    .chain()
                    .in_set(Step::Stage),
                (submit_git_commit, drain_git_commit, submit_push, drain_push)
                    .chain()
                    .in_set(Step::Push),
                (submit_local_state, drain_local_state, finish_canceled)
                    .chain()
                    .in_set(Step::Finalize),
            ),
        );
    }
}

fn submit_git_add(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncGitAdd>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        commands.entity(op.entity).insert(GitProcessTask::from((
            op.wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(op.storage.0.repository.clone()),
                args: vec!["add".into(), "--all".into()],
            },
        )));
    }
}

fn drain_git_add(
    mut ops: Populated<
        (Entity, &VaultWake, Has<SyncCanceling>, &mut GitProcessTask),
        With<SyncGitAdd>,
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
            .remove::<(GitProcessTask, SyncGitAdd)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(String::try_from) {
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_git_status(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncGitStatus>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        commands.entity(op.entity).insert(GitProcessTask::from((
            op.wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(op.storage.0.repository.clone()),
                args: vec!["status".into(), "--porcelain".into()],
            },
        )));
    }
}

fn drain_git_status(
    mut ops: Populated<SyncGitTask, With<SyncGitStatus>>,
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
            .remove::<(GitProcessTask, SyncGitStatus)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(String::try_from) {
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_git_commit(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncGitCommit>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        commands.entity(op.entity).insert(GitProcessTask::from((
            op.wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(op.storage.0.repository.clone()),
                args: vec![
                    "-c".into(),
                    "commit.gpgSign=false".into(),
                    "commit".into(),
                    "-m".into(),
                    "Sync vmux Vault".into(),
                ],
            },
        )));
    }
}

fn drain_git_commit(
    mut ops: Populated<SyncGitTask, With<SyncGitCommit>>,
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
            .remove::<(GitProcessTask, SyncGitCommit)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(String::try_from) {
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_push(
    ops: Populated<
        (Entity, &AcceptedStorage, &SyncBranch, &VaultWake),
        (
            With<SyncPush>,
            Without<GitProcessTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, branch, wake) in &ops {
        let refspec = format!("refs/heads/{}", branch.0);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository.clone()),
                args: vec![
                    "push".into(),
                    "-u".into(),
                    "--".into(),
                    "origin".into(),
                    refspec,
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_push(
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    keys: Query<&Generation<VaultKey>, With<VaultKey>>,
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(outcome) if outcome.success => {
                commands.entity(entity).insert(SyncWriteLocalState);
            }
            Ok(outcome) => {
                let combined =
                    format!("{}\n{}", outcome.stderr, outcome.stdout).to_ascii_lowercase();
                let remote_refusal = combined.contains("non-fast-forward")
                    || combined.contains("fetch first")
                    || combined.contains("cannot lock ref");
                if remote_refusal {
                    if attempt.0 < 2 {
                        let valid = !canceled.is_some_and(|flag| flag.0.load(Ordering::Acquire))
                            && namespaces
                                .get(target.entity())
                                .is_ok_and(|generation| generation.value == accepted.0)
                            && loan
                                .and_then(|loan| loan.owner.zip(loan.generation))
                                .is_none_or(|(owner, expected)| {
                                    keys.get(owner)
                                        .is_ok_and(|current| current.value == expected)
                                });
                        if !valid {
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
                } else {
                    let error = String::try_from(outcome)
                        .err()
                        .unwrap_or_else(|| "Vault push failed".to_string());
                    commands
                        .entity(entity)
                        .remove::<(RepoClaim, SyncKeyLoan)>()
                        .insert(VaultOperationOutcome(Err(error)));
                }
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

fn submit_local_state(
    ops: Populated<
        VaultStorageWake,
        (
            With<SyncWriteLocalState>,
            Without<LocalStateWriteTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let root = op.storage.0.root.clone();
        let repository = op.storage.0.repository.clone();
        commands
            .entity(op.entity)
            .insert(LocalStateWriteTask::from((
                op.wake,
                job_wake.as_deref(),
                move || {
                    let files = BTreeMap::<String, LocalEntry>::try_from(VaultSync(&root))?;
                    <()>::try_from(VaultLocalStateFile(&repository, &files))
                },
            )));
    }
}

fn drain_local_state(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
                Ok(VaultOperationOutput::from(message))
            }
            Err(error) => Err(error),
        };
        commands
            .entity(entity)
            .insert(VaultOperationOutcome(outcome));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn finish_canceled(
    ops: Populated<
        (Entity, &VaultWake),
        (
            With<SyncCanceling>,
            Without<RecoveryDecryptTask>,
            Without<ManifestReadTask>,
            Without<GitProcessTask>,
            Without<SyncKeyPending>,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
