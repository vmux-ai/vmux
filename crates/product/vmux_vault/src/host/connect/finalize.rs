use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::{
    CollectFilesTask, ConnectActive, ConnectAwaitReconcile, ConnectCanceling,
    ConnectCheckCreateOrigin, ConnectCheckRecipients, ConnectCheckoutBranch, ConnectCollectAfter,
    ConnectCollectBefore, ConnectDecodeRemote, ConnectEnsureRepo, ConnectFetch,
    ConnectFolderCheckBare, ConnectFolderInitBare, ConnectGhRepoCreate, ConnectGitAdd,
    ConnectGitCommit, ConnectGitStatus, ConnectGitTask, ConnectInitAcquireKey, ConnectInitCheck,
    ConnectInitCreateKey, ConnectInitLoadPrevious, ConnectInstallOrigin, ConnectKeyLoan,
    ConnectKeyPending, ConnectListRemoteRefs, ConnectLoadRemoteKey, ConnectLocalBranch,
    ConnectPendingClaim, ConnectPendingFailure, ConnectPhase, ConnectPush,
    ConnectReadCurrentBranch, ConnectReadPreviousOrigin, ConnectReadRemoteManifest,
    ConnectRemoteUrl, ConnectResolveRemoteHead, ConnectResolveUrl, ConnectRestoreOriginApply,
    ConnectRestoreOriginCheck, ConnectResultMessage, ConnectSetHead, ConnectSetUpstream,
    ConnectValidateLog, ConnectVerifyRemoteRef, ConnectWriteLocalState, ConnectWriteSnapshot,
    FailConnect, FolderDialogTask, FsUnitTask, InitCheckTask, LocalStateWriteTask, OriginMutation,
    RecoveryCheckTask, SnapshotLoadTask, SnapshotWriteTask,
};
use crate::storage::{LocalEntry, VaultGitExec, VaultLocalStateFile, VaultStatus, VaultSync};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct FinalizePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Push,
    LocalState,
    RestoreOrigin,
    Cancel,
}

impl Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                Step::Push,
                Step::LocalState,
                Step::RestoreOrigin,
                Step::Cancel,
            )
                .chain()
                .in_set(ConnectPhase::Finalize),
        )
        .add_systems(
            Update,
            (
                (submit_push, drain_push).chain().in_set(Step::Push),
                (submit_local_state, drain_local_state)
                    .chain()
                    .in_set(Step::LocalState),
                (
                    submit_restore_origin_check,
                    drain_restore_origin_check,
                    submit_restore_origin_apply,
                    drain_restore_origin_apply,
                )
                    .chain()
                    .in_set(Step::RestoreOrigin),
                finish_canceled.in_set(Step::Cancel),
            ),
        );
    }
}

fn submit_push(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectLocalBranch, &VaultWake),
        (
            With<ConnectPush>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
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
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectPush>>,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (mut op, has_origin) in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectPush)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(String::try_from) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectWriteLocalState);
            }
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_local_state(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectWriteLocalState>,
            Without<LocalStateWriteTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let root = storage.0.root.clone();
        let repository = storage.0.repository.clone();
        let task = LocalStateWriteTask::from((wake, job_wake.as_deref(), move || {
            let files = BTreeMap::<String, LocalEntry>::try_from(VaultSync(&root))?;
            <()>::try_from(VaultLocalStateFile(&repository, &files))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_local_state(
    mut ops: Populated<
        (
            Entity,
            Option<&ConnectResultMessage>,
            Option<&ConnectRemoteUrl>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut LocalStateWriteTask,
        ),
        With<ConnectWriteLocalState>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, result_message, url, has_origin, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(LocalStateWriteTask, ConnectWriteLocalState)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(()) => {
                let message = result_message
                    .map(|m| m.0.clone())
                    .or_else(|| {
                        url.and_then(|u| {
                            Option::<String>::from(&VaultStatus {
                                remote: u.0.clone(),
                                ..VaultStatus::default()
                            })
                        })
                    })
                    .unwrap_or_default();
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan, OriginMutation)>()
                    .insert(VaultOperationOutcome(Ok(VaultOperationOutput::from(
                        message,
                    ))));
            }
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_restore_origin_check(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectRestoreOriginCheck>,
            Without<GitProcessTask>,
            Without<FsUnitTask>,
            Without<InitCheckTask>,
            Without<ConnectKeyPending>,
            Without<RecoveryCheckTask>,
            Without<SnapshotLoadTask>,
            Without<CollectFilesTask>,
            Without<ConnectAwaitReconcile>,
            Without<SnapshotWriteTask>,
            Without<LocalStateWriteTask>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository.clone()),
                args: vec!["remote".into(), "get-url".into(), "origin".into()],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_restore_origin_check(
    mut ops: Populated<
        (
            Entity,
            &OriginMutation,
            &ConnectPendingFailure,
            &VaultWake,
            &mut GitProcessTask,
        ),
        With<ConnectRestoreOriginCheck>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, mutation, failure, wake, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectRestoreOriginCheck)>();
        let current = result
            .ok()
            .and_then(|outcome| String::try_from(outcome).ok())
            .unwrap_or_default();
        if current == mutation.installed {
            commands.entity(entity).insert(ConnectRestoreOriginApply);
        } else {
            let error = failure.0.clone();
            commands
                .entity(entity)
                .remove::<(
                    ConnectActive,
                    ConnectCanceling,
                    RepoClaim,
                    ConnectKeyLoan,
                    OriginMutation,
                    ConnectPendingFailure,
                )>()
                .insert(VaultOperationOutcome(Err(error)));
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_restore_origin_apply(
    ops: Populated<
        (Entity, &AcceptedStorage, &OriginMutation, &VaultWake),
        (With<ConnectRestoreOriginApply>, Without<GitProcessTask>),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, mutation, wake) in &ops {
        let args = match &mutation.previous {
            Some(previous) => vec![
                "remote".into(),
                "set-url".into(),
                "--".into(),
                "origin".into(),
                previous.clone(),
            ],
            None => vec!["remote".into(), "remove".into(), "origin".into()],
        };
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository.clone()),
                args,
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_restore_origin_apply(
    mut ops: Populated<
        (
            Entity,
            &ConnectPendingFailure,
            &VaultWake,
            &mut GitProcessTask,
        ),
        With<ConnectRestoreOriginApply>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, failure, wake, mut task) in &mut ops {
        if TaskPoll(job_wake.as_deref()).poll(&mut task.0).is_none() {
            continue;
        }
        let error = failure.0.clone();
        commands
            .entity(entity)
            .remove::<(
                GitProcessTask,
                ConnectRestoreOriginApply,
                ConnectActive,
                ConnectCanceling,
                RepoClaim,
                ConnectKeyLoan,
                OriginMutation,
                ConnectPendingFailure,
            )>()
            .insert(VaultOperationOutcome(Err(error)));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn finish_canceled(
    ops: Populated<
        (Entity, Has<OriginMutation>, &VaultWake),
        (
            With<ConnectCanceling>,
            Without<FolderDialogTask>,
            Without<GitProcessTask>,
            Without<FsUnitTask>,
            Without<InitCheckTask>,
            Without<ConnectKeyPending>,
            Without<RecoveryCheckTask>,
            Without<SnapshotLoadTask>,
            Without<CollectFilesTask>,
            Without<ConnectAwaitReconcile>,
            Without<SnapshotWriteTask>,
            Without<LocalStateWriteTask>,
            Without<ConnectRestoreOriginCheck>,
            Without<ConnectRestoreOriginApply>,
            Without<VaultOperationOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, has_origin, wake) in &ops {
        commands
            .entity(entity)
            .remove::<(
                ConnectPendingClaim,
                ConnectFolderCheckBare,
                ConnectFolderInitBare,
                ConnectEnsureRepo,
                ConnectResolveUrl,
                ConnectReadPreviousOrigin,
                ConnectInstallOrigin,
                ConnectFetch,
                ConnectSetHead,
                ConnectResolveRemoteHead,
                ConnectVerifyRemoteRef,
                ConnectListRemoteRefs,
            )>()
            .remove::<(
                ConnectValidateLog,
                ConnectReadRemoteManifest,
                ConnectLoadRemoteKey,
                ConnectCheckRecipients,
                ConnectCheckoutBranch,
                ConnectSetUpstream,
                ConnectDecodeRemote,
                ConnectCollectBefore,
                ConnectCollectAfter,
                ConnectInitCheck,
                ConnectInitAcquireKey,
                ConnectInitCreateKey,
            )>()
            .remove::<(
                ConnectInitLoadPrevious,
                ConnectWriteSnapshot,
                ConnectGitAdd,
                ConnectGitStatus,
                ConnectGitCommit,
                ConnectCheckCreateOrigin,
                ConnectGhRepoCreate,
                ConnectReadCurrentBranch,
                ConnectPush,
                ConnectWriteLocalState,
            )>();
        if has_origin {
            commands.entity(entity).insert((
                ConnectPendingFailure("Vault connection canceled".to_string()),
                ConnectRestoreOriginCheck,
            ));
        } else {
            commands
                .entity(entity)
                .remove::<(ConnectActive, ConnectCanceling, RepoClaim, ConnectKeyLoan)>()
                .insert(VaultOperationOutcome(Err(
                    "Vault connection canceled".to_string()
                )));
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
