use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::super::reconcile::{ReconcileDone, ReconcileInputs, ReconcileLauncher, ReconcileRetire};
use super::{
    CollectFilesTask, ConnectActive, ConnectAwaitReconcile, ConnectCanceling,
    ConnectCheckoutBranch, ConnectCollectAfter, ConnectCollectBefore, ConnectCommitMessage,
    ConnectDecodeRemote, ConnectKeyLoan, ConnectLocalBranch, ConnectLocalFiles,
    ConnectLockedRemote, ConnectPhase, ConnectRemoteBranch, ConnectRemoteFiles, ConnectRemoteUrl,
    ConnectResultMessage, ConnectSetUpstream, ConnectWriteSnapshot, FailureRouter, OriginMutation,
    SnapshotLoadTask,
};
use crate::driver::vault::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultWake,
};
use crate::storage::{VaultRepositoryPath, VaultSync};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use vmux_ecs::{JobWake, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct HydratePlugin;

impl Plugin for HydratePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_checkout_branch,
                drain_checkout_branch,
                submit_set_upstream,
                drain_set_upstream,
                submit_decode_remote,
                drain_decode_remote,
                submit_collect_before,
                drain_collect_before,
                adopt_reconcile,
                submit_collect_after,
                drain_collect_after,
            )
                .chain()
                .in_set(ConnectPhase::Hydrate),
        );
    }
}

fn submit_checkout_branch(
    ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &ConnectRemoteBranch,
            &VaultWake,
            Has<OriginMutation>,
        ),
        (
            With<ConnectCheckoutBranch>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake, has_origin) in &ops {
        let branch = remote
            .0
            .strip_prefix("origin/")
            .unwrap_or(&remote.0)
            .to_string();
        if branch.is_empty()
            || branch.starts_with('-')
            || branch
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
            || remote.0.starts_with('-')
        {
            commands.entity(entity).remove::<ConnectCheckoutBranch>();
            failures.fail(
                entity,
                has_origin,
                "Invalid remote Vault branch name.".to_string(),
            );
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "checkout".into(),
                "-B".into(),
                branch.clone(),
                format!("refs/remotes/origin/{branch}"),
            ],
        );
        commands
            .entity(entity)
            .insert((ConnectLocalBranch(branch), task));
    }
}

fn drain_checkout_branch(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectCheckoutBranch>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectCheckoutBranch)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectSetUpstream);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_set_upstream(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectSetUpstream>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "branch".into(),
                "--set-upstream-to".into(),
                remote.0.clone(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_set_upstream(
    mut ops: Query<
        (
            Entity,
            Option<&ConnectResultMessage>,
            Option<&ConnectRemoteUrl>,
            Has<ConnectLockedRemote>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectSetUpstream>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, result_message, url, locked, has_origin, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectSetUpstream)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) if locked => {
                let message = result_message
                    .map(|m| m.0.clone())
                    .or_else(|| {
                        url.and_then(|u| crate::storage::VaultStatus::sanitize_remote_url(&u.0))
                    })
                    .unwrap_or_default();
                commands
                    .entity(entity)
                    .remove::<(ConnectActive, RepoClaim, OriginMutation)>()
                    .insert(VaultOperationOutcome(Ok(VaultOperationOutput::message(
                        message,
                    ))));
            }
            Ok(_) => {
                commands.entity(entity).insert((
                    ConnectCommitMessage("Connect vmux Vault".to_string()),
                    ConnectDecodeRemote,
                ));
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_decode_remote(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectKeyLoan, &VaultWake),
        (
            With<ConnectDecodeRemote>,
            Without<SnapshotLoadTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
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
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut SnapshotLoadTask,
        ),
        With<ConnectDecodeRemote>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(SnapshotLoadTask, ConnectDecodeRemote)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(files) => {
                commands
                    .entity(entity)
                    .insert((ConnectRemoteFiles(files), ConnectCollectBefore));
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_collect_before(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectCollectBefore>,
            Without<CollectFilesTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let root = storage.0.root().to_path_buf();
        let task =
            crate::driver::vault::VaultWakeHandle(wake).spawn(move || VaultSync::collect(&root));
        commands.entity(entity).insert(CollectFilesTask(task));
    }
}

fn drain_collect_before(
    mut ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &ConnectRemoteFiles,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut CollectFilesTask,
        ),
        With<ConnectCollectBefore>,
    >,
    mut reconcile: ReconcileLauncher,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, storage, remote, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, ConnectCollectBefore)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(local) => {
                let session = reconcile.spawn(
                    entity,
                    storage.0.root().to_path_buf(),
                    wake.clone(),
                    ReconcileInputs {
                        baseline: BTreeMap::new(),
                        local,
                        remote: remote.0.clone(),
                    },
                );
                commands
                    .entity(entity)
                    .insert(ConnectAwaitReconcile(session));
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn adopt_reconcile(
    ops: Query<(
        Entity,
        &ConnectAwaitReconcile,
        &VaultWake,
        Has<OriginMutation>,
        Has<ConnectCanceling>,
    )>,
    sessions: Query<&ReconcileDone>,
    mut failures: FailureRouter,
    mut commands: Commands,
) {
    for (entity, wait, wake, has_origin, canceling) in &ops {
        let Ok(done) = sessions.get(wait.0) else {
            continue;
        };
        commands.entity(wait.0).insert(ReconcileRetire);
        commands.entity(entity).remove::<ConnectAwaitReconcile>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match &done.0 {
            Ok(_) => {
                commands.entity(entity).insert(ConnectCollectAfter);
            }
            Err(error) => failures.fail(entity, has_origin, error.clone()),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_collect_after(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectCollectAfter>,
            Without<CollectFilesTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let root = storage.0.root().to_path_buf();
        let task =
            crate::driver::vault::VaultWakeHandle(wake).spawn(move || VaultSync::collect(&root));
        commands.entity(entity).insert(CollectFilesTask(task));
    }
}

fn drain_collect_after(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut CollectFilesTask,
        ),
        With<ConnectCollectAfter>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, ConnectCollectAfter)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(files) => {
                commands
                    .entity(entity)
                    .insert((ConnectLocalFiles(files), ConnectWriteSnapshot));
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
