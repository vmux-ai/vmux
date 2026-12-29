use super::super::key::{
    AcceptedStorage, EcsKeyCall, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::super::process::{GitProcessTask, ProcessOutcome, VaultStorageWake, VaultWake};
use super::super::sync::VaultRepoPath;
use super::{
    ConnectAfterInitPush, ConnectCanceling, ConnectCheckRecipients, ConnectCheckoutBranch,
    ConnectCommitMessage, ConnectGitTask, ConnectInitCheck, ConnectKeyError, ConnectKeyLoan,
    ConnectKeyPending, ConnectListRemoteRefs, ConnectLoadRemoteKey, ConnectLockedRemote,
    ConnectPhase, ConnectReadRemoteManifest, ConnectRemoteBranch, ConnectValidateLog,
    ConnectVaultId, FailConnect, OriginMutation,
};
use crate::storage::{MANIFEST_FILE, RemoteManifest, VaultGitExec};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::task::Waker;
use vmux_ecs::{JobWake, OperationBundle, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct InspectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Refs,
    Manifest,
    Key,
}

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Refs, Step::Manifest, Step::Key)
                .chain()
                .in_set(ConnectPhase::Inspect),
        )
        .add_systems(
            Update,
            (
                (
                    submit_list_remote_refs,
                    drain_list_remote_refs,
                    submit_validate_log,
                    drain_validate_log,
                )
                    .chain()
                    .in_set(Step::Refs),
                (submit_read_remote_manifest, drain_read_remote_manifest)
                    .chain()
                    .in_set(Step::Manifest),
                (
                    submit_remote_key_load,
                    drain_remote_key_load,
                    submit_check_recipients,
                    drain_check_recipients,
                )
                    .chain()
                    .in_set(Step::Key),
            ),
        );
    }
}

fn submit_list_remote_refs(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectListRemoteRefs>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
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
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec![
                    "for-each-ref".into(),
                    "--format=%(refname:short)".into(),
                    "refs/remotes/origin".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_list_remote_refs(
    mut ops: Populated<ConnectGitTask, With<ConnectListRemoteRefs>>,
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
            .remove::<(GitProcessTask, ConnectListRemoteRefs)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let branches: Vec<String> = result
            .ok()
            .and_then(|outcome| outcome.text().ok())
            .unwrap_or_default()
            .lines()
            .filter(|branch| *branch != "origin/HEAD" && !branch.is_empty())
            .map(str::to_string)
            .collect();
        if branches.len() == 1 {
            commands
                .entity(entity)
                .insert((ConnectRemoteBranch(branches[0].clone()), ConnectValidateLog));
        } else {
            commands.entity(entity).insert((
                ConnectAfterInitPush,
                ConnectCommitMessage("Initialize vmux Vault".to_string()),
                ConnectInitCheck,
            ));
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_validate_log(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectValidateLog>,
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
                    "log".into(),
                    remote.0.clone(),
                    "--name-only".into(),
                    "--pretty=format:".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_log(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectValidateLog>>,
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
            .remove::<(GitProcessTask, ConnectValidateLog)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(entries) => {
                let valid = entries
                    .lines()
                    .map(str::trim)
                    .all(|entry| entry.is_empty() || VaultRepoPath::try_from(entry).is_ok());
                if valid {
                    commands.entity(entity).insert(ConnectReadRemoteManifest);
                } else {
                    commands.queue(FailConnect {
                        entity,
                        has_origin,
                        error: "selected repository contains plaintext or non-Vault history"
                            .to_string(),
                    });
                }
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

fn submit_read_remote_manifest(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectReadRemoteManifest>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let spec = format!("{}:{MANIFEST_FILE}", remote.0);
        let task = GitProcessTask::from((
            wake,
            job_wake.as_deref(),
            VaultGitExec {
                dir: Some(storage.0.repository().to_path_buf()),
                args: vec!["show".into(), spec],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_read_remote_manifest(
    mut ops: Populated<(ConnectGitTask, Has<OriginMutation>), With<ConnectReadRemoteManifest>>,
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
            .remove::<(GitProcessTask, ConnectReadRemoteManifest)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let manifest = result
            .and_then(ProcessOutcome::text)
            .and_then(|source| RemoteManifest::try_from(source.as_bytes()));
        match manifest {
            Ok(manifest) => {
                commands
                    .entity(entity)
                    .insert((ConnectVaultId(manifest.vault_id), ConnectLoadRemoteKey));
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

fn submit_remote_key_load(
    ops: Populated<
        (Entity, &KeyPort, &ConnectVaultId, &VaultWake),
        (
            With<ConnectLoadRemoteKey>,
            Without<ConnectKeyPending>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, port, vault_id, wake) in &ops {
        let request = commands
            .spawn((
                OperationBundle::named("vault.key.load").running(),
                OperationRetained,
                KeyRequester(port.origin),
                VaultId(vault_id.0.clone()),
                LoadKey,
                EcsKeyCall,
            ))
            .id();
        commands.entity(entity).insert(ConnectKeyPending(request));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_remote_key_load(
    ops: Populated<
        (
            Entity,
            &ConnectKeyPending,
            &VaultWake,
            Has<ConnectCanceling>,
        ),
        With<ConnectLoadRemoteKey>,
    >,
    outcomes: Query<&KeyOutcome>,
    mut commands: Commands,
) {
    for (entity, request, wake, canceling) in &ops {
        let Ok(outcome) = outcomes.get(request.0) else {
            continue;
        };
        commands.entity(request.0).despawn();
        commands
            .entity(entity)
            .remove::<(ConnectKeyPending, ConnectLoadRemoteKey)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match &outcome.result {
            Ok(key) => {
                commands.entity(entity).insert((
                    ConnectKeyLoan {
                        key: Zeroizing::new(key.to_vec()),
                        owner: outcome.owner,
                        generation: outcome.generation,
                    },
                    ConnectCheckoutBranch,
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((ConnectKeyError(error.clone()), ConnectCheckRecipients));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_check_recipients(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectCheckRecipients>,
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
                    "ls-tree".into(),
                    "-r".into(),
                    "--name-only".into(),
                    remote.0.clone(),
                    "keys".into(),
                ],
            },
        ));
        commands.entity(entity).insert(task);
    }
}

fn drain_check_recipients(
    mut ops: Populated<
        (
            Entity,
            &ConnectKeyError,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectCheckRecipients>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, key_error, wake, has_origin, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(GitProcessTask, ConnectCheckRecipients, ConnectKeyError)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(keys) if !keys.is_empty() => {
                commands
                    .entity(entity)
                    .insert((ConnectLockedRemote, ConnectCheckoutBranch));
            }
            Ok(_) => commands.queue(FailConnect {
                entity,
                has_origin,
                error: key_error.0.clone(),
            }),
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
