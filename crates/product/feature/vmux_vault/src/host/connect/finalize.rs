use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, GitProcesses, ProcessOutcome, RepoClaim, VaultOperationOutcome,
    VaultStorageWake, VaultTasks, VaultWake,
};
use super::{
    CollectFilesTask, ConnectActive, ConnectAwaitReconcile, ConnectCanceling,
    ConnectCheckCreateOrigin, ConnectCheckRecipients, ConnectCheckoutBranch, ConnectCollectAfter,
    ConnectCollectBefore, ConnectDecodeRemote, ConnectEnsureRepo, ConnectFetch,
    ConnectFolderCheckBare, ConnectFolderInitBare, ConnectGhRepoCreate, ConnectGitAdd,
    ConnectGitCommit, ConnectGitStatus, ConnectGitTask, ConnectInitAcquireKey, ConnectInitCheck,
    ConnectInitCreateKey, ConnectInitLoadPrevious, ConnectInstallOrigin, ConnectKeyLoan,
    ConnectKeyRequest, ConnectListRemoteRefs, ConnectLoadRemoteKey, ConnectLocalBranch,
    ConnectPendingClaim, ConnectPendingFailure, ConnectPhase, ConnectPush,
    ConnectReadCurrentBranch, ConnectReadPreviousOrigin, ConnectReadRemoteManifest,
    ConnectRemoteUrl, ConnectResolveRemoteHead, ConnectResolveUrl, ConnectRestoreOriginApply,
    ConnectRestoreOriginCheck, ConnectResultMessage, ConnectSetHead, ConnectSetUpstream,
    ConnectValidateLog, ConnectVerifyRemoteRef, ConnectWriteLocalState, ConnectWriteSnapshot,
    FailureRouter, FolderDialogTask, FsUnitTask, InitCheckTask, LocalStateWriteTask,
    OriginMutation, RecoveryCheckTask, SnapshotLoadTask, SnapshotWriteTask,
};
use crate::storage::VaultLocalState;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

pub(super) struct FinalizePlugin;

impl Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_push,
                drain_push,
                submit_local_state,
                drain_local_state,
                submit_restore_origin_check,
                drain_restore_origin_check,
                submit_restore_origin_apply,
                drain_restore_origin_apply,
                finish_canceled,
            )
                .chain()
                .in_set(ConnectPhase::Finalize),
        );
    }
}

fn submit_push(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectLocalBranch, &VaultWake),
        (
            With<ConnectPush>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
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
    mut ops: Query<(ConnectGitTask, Has<OriginMutation>), With<ConnectPush>>,
    mut failures: FailureRouter,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (mut op, has_origin) in &mut ops {
        let (entity, wake, canceling, task) = (op.entity, op.wake, op.canceling, &mut op.task);
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectPush)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectWriteLocalState);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        tasks.notify(wake);
    }
}

fn submit_local_state(
    ops: Query<
        VaultStorageWake,
        (
            With<ConnectWriteLocalState>,
            Without<LocalStateWriteTask>,
            Without<ConnectCanceling>,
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
            Option<&ConnectResultMessage>,
            Option<&ConnectRemoteUrl>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut LocalStateWriteTask,
        ),
        With<ConnectWriteLocalState>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (entity, result_message, url, has_origin, wake, canceling, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(LocalStateWriteTask, ConnectWriteLocalState)>();
        if canceling {
            tasks.notify(wake);
            continue;
        }
        match result {
            Ok(()) => {
                let message = result_message
                    .map(|m| m.0.clone())
                    .or_else(|| {
                        url.and_then(|u| crate::storage::VaultStatus::sanitize_remote_url(&u.0))
                    })
                    .unwrap_or_default();
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, ConnectKeyLoan, OriginMutation)>()
                    .insert(VaultOperationOutcome(Ok(VaultOperationOutput::message(
                        message,
                    ))));
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        tasks.notify(wake);
    }
}

fn submit_restore_origin_check(
    ops: Query<
        VaultStorageWake,
        (
            With<ConnectRestoreOriginCheck>,
            Without<GitProcessTask>,
            Without<FsUnitTask>,
            Without<InitCheckTask>,
            Without<ConnectKeyRequest>,
            Without<RecoveryCheckTask>,
            Without<SnapshotLoadTask>,
            Without<CollectFilesTask>,
            Without<ConnectAwaitReconcile>,
            Without<SnapshotWriteTask>,
            Without<LocalStateWriteTask>,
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
            vec!["remote".into(), "get-url".into(), "origin".into()],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_restore_origin_check(
    mut ops: Query<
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
    tasks: VaultTasks,
) {
    for (entity, mutation, failure, wake, mut task) in &mut ops {
        let Some(result) = tasks.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectRestoreOriginCheck)>();
        let current = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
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
        tasks.notify(wake);
    }
}

fn submit_restore_origin_apply(
    ops: Query<
        (Entity, &AcceptedStorage, &OriginMutation, &VaultWake),
        (With<ConnectRestoreOriginApply>, Without<GitProcessTask>),
    >,
    git: GitProcesses,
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
        let task = git.spawn(wake, storage.0.repository().to_path_buf(), args);
        commands.entity(entity).insert(task);
    }
}

fn drain_restore_origin_apply(
    mut ops: Query<
        (
            Entity,
            &ConnectPendingFailure,
            &VaultWake,
            &mut GitProcessTask,
        ),
        With<ConnectRestoreOriginApply>,
    >,
    mut commands: Commands,
    tasks: VaultTasks,
) {
    for (entity, failure, wake, mut task) in &mut ops {
        if tasks.poll(&mut task.0).is_none() {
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
        tasks.notify(wake);
    }
}

fn finish_canceled(
    ops: Query<
        (Entity, Has<OriginMutation>, &VaultWake),
        (
            With<ConnectCanceling>,
            Without<FolderDialogTask>,
            Without<GitProcessTask>,
            Without<FsUnitTask>,
            Without<InitCheckTask>,
            Without<ConnectKeyRequest>,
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
    tasks: VaultTasks,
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
        tasks.notify(wake);
    }
}
