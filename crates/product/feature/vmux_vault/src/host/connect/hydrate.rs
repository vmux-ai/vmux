use super::super::VaultOperationOutput;
use super::super::key::AcceptedStorage;
use super::super::process::{
    GitProcessTask, ProcessOutcome, RepoClaim, VaultOperationOutcome, VaultStorageWake, VaultWake,
};
use super::super::reconcile::{
    ReconcileCounts, ReconcileDone, ReconcileInputs, ReconcileRetire, ReconcileRoot,
    ReconcileSession, ReconcileSpawning,
};
use super::{
    CollectFilesTask, ConnectActive, ConnectAwaitReconcile, ConnectCanceling,
    ConnectCheckoutBranch, ConnectCollectAfter, ConnectCollectBefore, ConnectCommitMessage,
    ConnectDecodeRemote, ConnectGitTask, ConnectKeyLoan, ConnectLocalBranch, ConnectLocalFiles,
    ConnectLockedRemote, ConnectPhase, ConnectRemoteBranch, ConnectRemoteFiles, ConnectRemoteUrl,
    ConnectResultMessage, ConnectSetUpstream, ConnectWriteSnapshot, FailConnect, OriginMutation,
    SnapshotLoadTask,
};
use crate::storage::{
    LocalEntry, RemoteManifest, VaultGitExec, VaultRepositoryPath, VaultStatus, VaultSync,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::task::Waker;
use vmux_ecs::{JobWake, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct HydratePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Checkout,
    Decode,
    Reconcile,
    CollectAfter,
}

impl Plugin for HydratePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                Step::Checkout,
                Step::Decode,
                Step::Reconcile,
                Step::CollectAfter,
            )
                .chain()
                .in_set(ConnectPhase::Hydrate),
        )
        .add_systems(
            Update,
            (
                (
                    submit_checkout_branch,
                    drain_checkout_branch,
                    submit_set_upstream,
                    drain_set_upstream,
                )
                    .chain()
                    .in_set(Step::Checkout),
                (submit_decode_remote, drain_decode_remote)
                    .chain()
                    .in_set(Step::Decode),
                (submit_collect_before, drain_collect_before, adopt_reconcile)
                    .chain()
                    .in_set(Step::Reconcile),
                (submit_collect_after, drain_collect_after)
                    .chain()
                    .in_set(Step::CollectAfter),
            ),
        );
    }
}

fn submit_checkout_branch(
    ops: Populated<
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
    job_wake: Option<Res<JobWake>>,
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
            commands.queue(FailConnect {
                entity,
                has_origin,
                error: "Invalid remote Vault branch name.".to_string(),
            });
            wake.0
                .as_ref()
                .or(job_wake.as_deref().map(|w| &w.0))
                .unwrap_or(Waker::noop())
                .wake_by_ref();
            continue;
        }
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "checkout".into(),
                    "-B".into(),
                    branch.clone(),
                    format!("refs/remotes/origin/{branch}"),
                ],
            },
        ));
        commands
            .entity(entity)
            .insert((ConnectLocalBranch(branch), task));
    }
}

fn drain_checkout_branch(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectCheckoutBranch>>,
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
            .remove::<(GitProcessTask, ConnectCheckoutBranch)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) => {
                commands.entity(entity).insert(ConnectSetUpstream);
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

fn submit_set_upstream(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectSetUpstream>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "branch".into(),
                    "--set-upstream-to".into(),
                    remote.0.clone(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_set_upstream(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(_) if locked => {
                let message = result_message
                    .map(|m| m.0.clone())
                    .or_else(|| {
                        url.and_then(|u| {
                            VaultStatus {
                                remote: u.0.clone(),
                                ..VaultStatus::default()
                            }
                            .sanitized_remote()
                        })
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
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_decode_remote(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectKeyLoan, &VaultWake),
        (
            With<ConnectDecodeRemote>,
            Without<SnapshotLoadTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = SnapshotLoadTask::from((wake, job_wake.as_deref(), move || {
            let mut files = BTreeMap::new();
            RemoteManifest::try_from((
                &VaultRepositoryPath::at(&repository),
                key.as_slice(),
                &mut files,
            ))?;
            Ok(files)
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_decode_remote(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut SnapshotLoadTask,
        ),
        With<ConnectDecodeRemote>,
    >,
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(files) => {
                commands
                    .entity(entity)
                    .insert((ConnectRemoteFiles(files), ConnectCollectBefore));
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

fn submit_collect_before(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectCollectBefore>,
            Without<CollectFilesTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let root = storage.0.root().to_path_buf();
        let task = CollectFilesTask::from((wake, job_wake.as_deref(), move || {
            BTreeMap::<String, LocalEntry>::try_from(VaultSync(&root))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_collect_before(
    mut ops: Populated<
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
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(CollectFilesTask, ConnectCollectBefore)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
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
                            baseline: BTreeMap::new(),
                            local,
                            remote: remote.0.clone(),
                        },
                        ReconcileCounts::default(),
                        ReconcileSpawning,
                    ))
                    .id();
                commands
                    .entity(entity)
                    .insert(ConnectAwaitReconcile(session));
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

fn adopt_reconcile(
    ops: Populated<(
        Entity,
        &ConnectAwaitReconcile,
        &VaultWake,
        Has<OriginMutation>,
        Has<ConnectCanceling>,
    )>,
    sessions: Query<&ReconcileDone>,
    mut commands: Commands,
) {
    for (entity, wait, wake, has_origin, canceling) in &ops {
        let Ok(done) = sessions.get(wait.0) else {
            continue;
        };
        commands.entity(wait.0).insert(ReconcileRetire);
        commands.entity(entity).remove::<ConnectAwaitReconcile>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match &done.0 {
            Ok(_) => {
                commands.entity(entity).insert(ConnectCollectAfter);
            }
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error: error.clone(),
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_collect_after(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectCollectAfter>,
            Without<CollectFilesTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let root = storage.0.root().to_path_buf();
        let task = CollectFilesTask::from((wake, job_wake.as_deref(), move || {
            BTreeMap::<String, LocalEntry>::try_from(VaultSync(&root))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_collect_after(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut CollectFilesTask,
        ),
        With<ConnectCollectAfter>,
    >,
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(files) => {
                commands
                    .entity(entity)
                    .insert((ConnectLocalFiles(files), ConnectWriteSnapshot));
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
