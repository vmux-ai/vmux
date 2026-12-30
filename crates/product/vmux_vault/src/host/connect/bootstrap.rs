use super::super::key::{
    AcceptedStorage, CreateKey, EcsKeyCall, KeyOutcome, KeyPort, KeyRequester, LoadKey, VaultId,
};
use super::super::process::{VaultStorageWake, VaultWake};
use super::{
    ConnectCanceling, ConnectCollectAfter, ConnectGitAdd, ConnectInitAcquireKey, ConnectInitCheck,
    ConnectInitCreateKey, ConnectInitLoadPrevious, ConnectKeyError, ConnectKeyLoan,
    ConnectKeyPending, ConnectLocalFiles, ConnectPhase, ConnectRemoteFiles, ConnectVaultId,
    ConnectWriteSnapshot, FailConnect, InitCheckTask, OriginMutation, RecoveryCheckTask,
    SnapshotLoadTask, SnapshotWriteTask,
};
use crate::storage::{Hex, RecoveryEnvelope, RemoteManifest, VaultRepositoryPath};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::task::Waker;
use vmux_ecs::{JobWake, OperationBundle, OperationRetained, TaskPoll};
use zeroize::Zeroizing;

pub(super) struct BootstrapPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Check,
    Key,
    LoadPrevious,
    WriteSnapshot,
}

impl Plugin for BootstrapPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                Step::Check,
                Step::Key,
                Step::LoadPrevious,
                Step::WriteSnapshot,
            )
                .chain()
                .in_set(ConnectPhase::Bootstrap),
        )
        .add_systems(
            Update,
            (
                (submit_init_check, drain_init_check)
                    .chain()
                    .in_set(Step::Check),
                (submit_init_key, drain_init_key, drain_init_recovery_check)
                    .chain()
                    .in_set(Step::Key),
                (submit_init_load_previous, drain_init_load_previous)
                    .chain()
                    .in_set(Step::LoadPrevious),
                (submit_write_snapshot, drain_write_snapshot)
                    .chain()
                    .in_set(Step::WriteSnapshot),
            ),
        );
    }
}

fn submit_init_check(
    ops: Populated<
        VaultStorageWake,
        (
            With<ConnectInitCheck>,
            Without<InitCheckTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for op in &ops {
        let (entity, storage, wake) = (op.entity, op.storage, op.wake);
        let repository = storage.0.repository.clone();
        let task = InitCheckTask::from((wake, job_wake.as_deref(), move || {
            let vault = VaultRepositoryPath::from(repository.as_path());
            match RemoteManifest::try_from(&vault) {
                Ok(manifest) => Ok(Some(manifest)),
                Err(_) => {
                    <()>::try_from(&vault)?;
                    Ok(None)
                }
            }
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_init_check(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut InitCheckTask,
        ),
        With<ConnectInitCheck>,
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
            .remove::<(InitCheckTask, ConnectInitCheck)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(Some(manifest)) => {
                commands
                    .entity(entity)
                    .insert((ConnectVaultId(manifest.vault_id), ConnectInitAcquireKey));
            }
            Ok(None) => match Hex::try_from(16).map(String::from) {
                Ok(vault_id) => {
                    commands
                        .entity(entity)
                        .insert((ConnectVaultId(vault_id), ConnectInitCreateKey));
                }
                Err(error) => commands.queue(FailConnect {
                    entity,
                    has_origin,
                    error,
                }),
            },
            Err(error) => commands.queue(FailConnect {
                entity,
                has_origin,
                error,
            }),
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_init_key(
    ops: Populated<
        (
            Entity,
            &KeyPort,
            &ConnectVaultId,
            Has<ConnectInitCreateKey>,
            &VaultWake,
        ),
        (
            Or<(With<ConnectInitAcquireKey>, With<ConnectInitCreateKey>)>,
            Without<ConnectKeyPending>,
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
                    OperationBundle::named("vault.key.create").running(),
                    OperationRetained,
                    KeyRequester(port.origin),
                    VaultId(vault_id.0.clone()),
                    CreateKey,
                    EcsKeyCall,
                ))
                .id()
        } else {
            commands
                .spawn((
                    OperationBundle::named("vault.key.load").running(),
                    OperationRetained,
                    KeyRequester(port.origin),
                    VaultId(vault_id.0.clone()),
                    LoadKey,
                    EcsKeyCall,
                ))
                .id()
        };
        commands.entity(entity).insert(ConnectKeyPending(request));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_init_key(
    ops: Populated<
        (
            Entity,
            &AcceptedStorage,
            &ConnectKeyPending,
            Has<ConnectInitCreateKey>,
            Has<OriginMutation>,
            &VaultWake,
            Has<ConnectCanceling>,
        ),
        Or<(With<ConnectInitAcquireKey>, With<ConnectInitCreateKey>)>,
    >,
    outcomes: Query<&KeyOutcome>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, request, creating, has_origin, wake, canceling) in &ops {
        let Ok(outcome) = outcomes.get(request.0) else {
            continue;
        };
        commands.entity(request.0).despawn();
        commands.entity(entity).remove::<ConnectKeyPending>();
        if canceling {
            commands
                .entity(entity)
                .remove::<(ConnectInitAcquireKey, ConnectInitCreateKey)>();
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
                commands.queue(FailConnect {
                    entity,
                    has_origin,
                    error: error.clone(),
                });
            }
            Err(error) => {
                let repository = storage.0.repository.clone();
                let task = RecoveryCheckTask::from((wake, job_wake.as_deref(), move || {
                    Option::<RecoveryEnvelope>::try_from(&VaultRepositoryPath::from(
                        repository.as_path(),
                    ))
                    .is_ok_and(|envelope| envelope.is_some())
                }));
                commands
                    .entity(entity)
                    .insert((ConnectKeyError(error.clone()), task));
            }
        }
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_init_recovery_check(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        let message = if !has_recovery {
            "This Vault is locked on this device. No recovery method is registered. Open it on a device that can already unlock it, then add a Recovery Key."
                .to_string()
        } else {
            error.0.clone()
        };
        commands.queue(FailConnect {
            entity,
            has_origin,
            error: message,
        });
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_init_load_previous(
    ops: Populated<
        (Entity, &AcceptedStorage, &ConnectKeyLoan, &VaultWake),
        (
            With<ConnectInitLoadPrevious>,
            Without<SnapshotLoadTask>,
            Without<ConnectCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, loan, wake) in &ops {
        let repository = storage.0.repository.clone();
        let key = Zeroizing::new(loan.key.to_vec());
        let task = SnapshotLoadTask::from((wake, job_wake.as_deref(), move || {
            let mut files = BTreeMap::new();
            let _ = RemoteManifest::try_from((
                &VaultRepositoryPath::from(repository.as_path()),
                key.as_slice(),
                &mut files,
            ));
            Ok(files)
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_init_load_previous(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        if let Ok(files) = result
            && !files.is_empty()
        {
            commands.entity(entity).insert(ConnectRemoteFiles(files));
        }
        commands.entity(entity).insert(ConnectCollectAfter);
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_write_snapshot(
    ops: Populated<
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
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, vault_id, loan, files, previous, wake) in &ops {
        let repository = storage.0.repository.clone();
        let vault_id = vault_id.0.clone();
        let key = Zeroizing::new(loan.key.to_vec());
        let files = files.0.clone();
        let previous = previous.map(|p| p.0.clone());
        let task = SnapshotWriteTask::from((wake, job_wake.as_deref(), move || {
            VaultRepositoryPath::try_from((
                &VaultRepositoryPath::from(repository.as_path()),
                vault_id.as_str(),
                key.as_slice(),
                &files,
                previous.as_ref(),
            ))
            .map(|_| ())
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_write_snapshot(
    mut ops: Populated<
        (
            Entity,
            &VaultWake,
            Has<OriginMutation>,
            Has<ConnectCanceling>,
            &mut SnapshotWriteTask,
        ),
        With<ConnectWriteSnapshot>,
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
            .remove::<(SnapshotWriteTask, ConnectWriteSnapshot, ConnectLocalFiles)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok(()) => {
                commands.entity(entity).insert(ConnectGitAdd);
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
