use super::super::key::{
    AcceptedStorage, EcsKeyRequest, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::super::sync::VaultRepoPath;
use super::{
    ConnectAfterInitPush, ConnectCanceling, ConnectCheckRecipients, ConnectCheckoutBranch,
    ConnectCommitMessage, ConnectInitCheck, ConnectKeyError, ConnectKeyLoan, ConnectKeyRequest,
    ConnectListRemoteRefs, ConnectLoadRemoteKey, ConnectLockedRemote, ConnectPhase,
    ConnectReadRemoteManifest, ConnectRemoteBranch, ConnectValidateLog, ConnectVaultId,
    FailureRouter, OriginMutation,
};
use crate::driver::vault::{GitProcessTask, ProcessOutcome, VaultWake};
use crate::storage::{MANIFEST_FILE, RemoteManifest};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_list_remote_refs,
                drain_list_remote_refs,
                submit_validate_log,
                drain_validate_log,
                submit_read_remote_manifest,
                drain_read_remote_manifest,
                submit_remote_key_load,
                drain_remote_key_load,
                submit_check_recipients,
                drain_check_recipients,
            )
                .chain()
                .in_set(ConnectPhase::Inspect),
        );
    }
}

fn submit_list_remote_refs(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectListRemoteRefs>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec![
                "for-each-ref".into(),
                "--format=%(refname:short)".into(),
                "refs/remotes/origin".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_list_remote_refs(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectListRemoteRefs>,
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
            .remove::<(GitProcessTask, ConnectListRemoteRefs)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_validate_log(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectValidateLog>,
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
                "log".into(),
                remote.0.clone(),
                "--name-only".into(),
                "--pretty=format:".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_validate_log(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectValidateLog>,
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
            .remove::<(GitProcessTask, ConnectValidateLog)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(entries) => {
                let valid = entries
                    .lines()
                    .map(str::trim)
                    .all(|entry| entry.is_empty() || VaultRepoPath(entry).is_valid());
                if valid {
                    commands.entity(entity).insert(ConnectReadRemoteManifest);
                } else {
                    failures.fail(
                        entity,
                        has_origin,
                        "selected repository contains plaintext or non-Vault history".to_string(),
                    );
                }
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_read_remote_manifest(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectReadRemoteManifest>,
            Without<GitProcessTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, remote, wake) in &ops {
        let spec = format!("{}:{MANIFEST_FILE}", remote.0);
        let task = GitProcessTask::spawn(
            wake,
            storage.0.repository().to_path_buf(),
            vec!["show".into(), spec],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_read_remote_manifest(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut GitProcessTask,
        ),
        With<ConnectReadRemoteManifest>,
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
            .remove::<(GitProcessTask, ConnectReadRemoteManifest)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_remote_key_load(
    ops: Query<
        (Entity, &KeyPort, &ConnectVaultId, &VaultWake),
        (
            With<ConnectLoadRemoteKey>,
            Without<ConnectKeyRequest>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, port, vault_id, wake) in &ops {
        let request = commands
            .spawn((
                Operation::bundle("vault.key.load").unwrap().running(),
                OperationRetained,
                KeyRequester(port.origin),
                VaultId(vault_id.0.clone()),
                LoadKey,
                EcsKeyRequest,
            ))
            .id();
        commands.entity(entity).insert(ConnectKeyRequest(request));
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_remote_key_load(
    ops: Query<
        (
            Entity,
            &ConnectKeyRequest,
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
            .remove::<(ConnectKeyRequest, ConnectLoadRemoteKey)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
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
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_check_recipients(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectRemoteBranch, &VaultWake),
        (
            With<ConnectCheckRecipients>,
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
                "ls-tree".into(),
                "-r".into(),
                "--name-only".into(),
                remote.0.clone(),
                "keys".into(),
            ],
        );
        commands.entity(entity).insert(task);
    }
}

fn drain_check_recipients(
    mut ops: Query<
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
    mut failures: FailureRouter,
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
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result.and_then(ProcessOutcome::text) {
            Ok(keys) if !keys.is_empty() => {
                commands
                    .entity(entity)
                    .insert((ConnectLockedRemote, ConnectCheckoutBranch));
            }
            Ok(_) => failures.fail(entity, has_origin, key_error.0.clone()),
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
