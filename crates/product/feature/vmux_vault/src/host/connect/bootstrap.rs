use super::super::key::{
    AcceptedStorage, CreateKey, EcsKeyRequest, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::{
    ConnectCanceling, ConnectCollectAfter, ConnectGitAdd, ConnectInitAcquireKey, ConnectInitCheck,
    ConnectInitCreateKey, ConnectInitLoadPrevious, ConnectKeyError, ConnectKeyLoan,
    ConnectKeyRequest, ConnectLocalFiles, ConnectPhase, ConnectRemoteFiles, ConnectVaultId,
    ConnectWriteSnapshot, FailureRouter, InitCheckTask, OriginMutation, RecoveryCheckTask,
    SnapshotLoadTask, SnapshotWriteTask,
};
use crate::driver::vault::VaultWake;
use crate::storage::{Hex, RecoveryEnvelope, VaultRepositoryPath};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct BootstrapPlugin;

impl Plugin for BootstrapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_init_check,
                drain_init_check,
                submit_init_key,
                drain_init_key,
                drain_init_recovery_check,
                submit_init_load_previous,
                drain_init_load_previous,
                submit_write_snapshot,
                drain_write_snapshot,
            )
                .chain()
                .in_set(ConnectPhase::Bootstrap),
        );
    }
}

fn submit_init_check(
    ops: Query<
        (Entity, &AcceptedStorage, &VaultWake),
        (
            With<ConnectInitCheck>,
            Without<InitCheckTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
            let vault = VaultRepositoryPath::at(&repository);
            match vault.manifest() {
                Ok(manifest) => Ok(Some(manifest)),
                Err(_) => {
                    vault.validate_empty()?;
                    Ok(None)
                }
            }
        });
        commands.entity(entity).insert(InitCheckTask(task));
    }
}

fn drain_init_check(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut InitCheckTask,
        ),
        With<ConnectInitCheck>,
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
            .remove::<(InitCheckTask, ConnectInitCheck)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(Some(manifest)) => {
                commands
                    .entity(entity)
                    .insert((ConnectVaultId(manifest.vault_id), ConnectInitAcquireKey));
            }
            Ok(None) => match Hex::random(16) {
                Ok(vault_id) => {
                    commands
                        .entity(entity)
                        .insert((ConnectVaultId(vault_id), ConnectInitCreateKey));
                }
                Err(error) => failures.fail(entity, has_origin, error),
            },
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_init_key(
    ops: Query<
        (
            Entity,
            &KeyPort,
            &ConnectVaultId,
            Has<ConnectInitCreateKey>,
            &VaultWake,
        ),
        (
            Or<(With<ConnectInitAcquireKey>, With<ConnectInitCreateKey>)>,
            Without<ConnectKeyRequest>,
            Without<RecoveryCheckTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, port, vault_id, creating, wake) in &ops {
        let request = if creating {
            commands
                .spawn((
                    Operation::bundle("vault.key.create").unwrap().running(),
                    OperationRetained,
                    KeyRequester(port.origin),
                    VaultId(vault_id.0.clone()),
                    CreateKey,
                    EcsKeyRequest,
                ))
                .id()
        } else {
            commands
                .spawn((
                    Operation::bundle("vault.key.load").unwrap().running(),
                    OperationRetained,
                    KeyRequester(port.origin),
                    VaultId(vault_id.0.clone()),
                    LoadKey,
                    EcsKeyRequest,
                ))
                .id()
        };
        commands.entity(entity).insert(ConnectKeyRequest(request));
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_init_key(
    ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &ConnectKeyRequest,
            Has<ConnectInitCreateKey>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
        ),
        Or<(With<ConnectInitAcquireKey>, With<ConnectInitCreateKey>)>,
    >,
    outcomes: Query<&KeyOutcome>,
    mut failures: FailureRouter,
    mut commands: Commands,
) {
    for (entity, storage, request, creating, has_origin, wake, canceling) in &ops {
        let Ok(outcome) = outcomes.get(request.0) else {
            continue;
        };
        commands.entity(request.0).despawn();
        commands.entity(entity).remove::<ConnectKeyRequest>();
        if canceling {
            commands
                .entity(entity)
                .remove::<(ConnectInitAcquireKey, ConnectInitCreateKey)>();
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match &outcome.result {
            Ok(key) => {
                commands
                    .entity(entity)
                    .remove::<(ConnectInitAcquireKey, ConnectInitCreateKey)>()
                    .insert(ConnectKeyLoan {
                        key: Zeroizing::new(key.to_vec()),
                        owner: outcome.owner,
                        generation: outcome.generation,
                    });
                if creating {
                    commands.entity(entity).insert(ConnectCollectAfter);
                } else {
                    commands.entity(entity).insert(ConnectInitLoadPrevious);
                }
            }
            Err(error) if creating => {
                commands.entity(entity).remove::<ConnectInitCreateKey>();
                failures.fail(entity, has_origin, error.clone());
            }
            Err(error) => {
                let repository = storage.0.repository().to_path_buf();
                let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
                    RecoveryEnvelope::read(&repository).is_ok_and(|envelope| envelope.is_some())
                });
                commands
                    .entity(entity)
                    .insert((ConnectKeyError(error.clone()), RecoveryCheckTask(task)));
            }
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_init_recovery_check(
    mut ops: Query<
        (
            Entity,
            &ConnectKeyError,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut RecoveryCheckTask,
        ),
        With<ConnectInitAcquireKey>,
    >,
    mut failures: FailureRouter,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, error, has_origin, wake, canceling, mut task) in &mut ops {
        let Some(has_recovery) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(RecoveryCheckTask, ConnectKeyError, ConnectInitAcquireKey)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        let message = if !has_recovery {
            "This Vault is locked on this device. No recovery method is registered. Open it on a device that can already unlock it, then add a Recovery Key."
                .to_string()
        } else {
            error.0.clone()
        };
        failures.fail(entity, has_origin, message);
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_init_load_previous(
    ops: Query<
        (Entity, &AcceptedStorage, &ConnectKeyLoan, &VaultWake),
        (
            With<ConnectInitLoadPrevious>,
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
            let files = VaultRepositoryPath::at(&repository)
                .load_encrypted_snapshot(&key)
                .map(|(_, files)| files)
                .unwrap_or_default();
            Ok(files)
        });
        commands.entity(entity).insert(SnapshotLoadTask(task));
    }
}

fn drain_init_load_previous(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<ConnectCanceling>,
            &mut SnapshotLoadTask,
        ),
        With<ConnectInitLoadPrevious>,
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
            .remove::<(SnapshotLoadTask, ConnectInitLoadPrevious)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        if let Ok(files) = result
            && !files.is_empty()
        {
            commands.entity(entity).insert(ConnectRemoteFiles(files));
        }
        commands.entity(entity).insert(ConnectCollectAfter);
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_write_snapshot(
    ops: Query<
        (
            Entity,
            &AcceptedStorage,
            &ConnectVaultId,
            &ConnectKeyLoan,
            &ConnectLocalFiles,
            Option<&ConnectRemoteFiles>,
            &VaultWake,
        ),
        (
            With<ConnectWriteSnapshot>,
            Without<SnapshotWriteTask>,
            Without<ConnectCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, vault_id, loan, files, previous, wake) in &ops {
        let repository = storage.0.repository().to_path_buf();
        let vault_id = vault_id.0.clone();
        let key = Zeroizing::new(loan.key.to_vec());
        let files = files.0.clone();
        let previous = previous.map(|p| p.0.clone());
        let task = crate::driver::vault::VaultWakeHandle(wake).spawn(move || {
            VaultRepositoryPath::at(&repository).write_encrypted_snapshot(
                &vault_id,
                &key,
                &files,
                previous.as_ref(),
            )
        });
        commands.entity(entity).insert(SnapshotWriteTask(task));
    }
}

fn drain_write_snapshot(
    mut ops: Query<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut SnapshotWriteTask,
        ),
        With<ConnectWriteSnapshot>,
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
            .remove::<(SnapshotWriteTask, ConnectWriteSnapshot, ConnectLocalFiles)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(entity).insert(ConnectGitAdd);
            }
            Err(error) => failures.fail(entity, has_origin, error),
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
