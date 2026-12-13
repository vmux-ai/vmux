use super::super::key::{
    AcceptedStorage, EcsKeyRequest, KeyAdmission, KeyCanceled, KeyNamespace, KeyOutcome,
    KeyPermissions, KeyPort, KeyRequester, StoreKey, StoreRequest, VaultId, VaultNamespace,
};
use super::super::{
    ReadyVaultOperation, VaultOperationRequest, VaultRegistry, VaultStatusProjection,
};
use super::{
    RecoveryDecrypt, RecoveryDecryptTask, RecoveryStoreKey, RecoveryUnlockMode,
    RecoveryUnlockRequest, SyncActive, SyncBaseline, SyncCanceling, SyncCheckRepo,
    SyncCollectBefore, SyncKeyLoan, SyncKeyRequest, SyncManifest, SyncPendingClaim, SyncPhase,
    SyncRemoteFiles, SyncValidity,
};
use crate::driver::vault::{ActiveVaultOperation, RepoClaim, VaultOperationOutcome, VaultWake};
use crate::state::{VaultSyncRequest, VaultUnlockRecoveryKeyRequest};
use crate::storage::VaultRecovery;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vmux_ecs::{
    Generation, JobWake, Operation, OperationRetained, OperationTarget, OperationTargetRevision,
    TaskPoll,
};
use zeroize::Zeroizing;

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                admit,
                admit_recovery_unlock,
                cancel,
                claim_repo,
                submit_recovery_decrypt,
                drain_recovery_decrypt,
                drain_recovery_store,
            )
                .chain()
                .in_set(SyncPhase::Intake),
        );
    }
}

fn admit(
    operations: Query<
        Entity,
        (
            With<VaultOperationRequest<VaultSyncRequest>>,
            Added<ReadyVaultOperation>,
        ),
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for entity in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        let canceled = Arc::new(AtomicBool::new(false));
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.sync").unwrap().running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                ActiveVaultOperation,
                SyncActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(canceled),
                KeyPermissions {
                    load: true,
                    observe: false,
                    create: false,
                    store: false,
                },
                wake.clone(),
                SyncPendingClaim,
            ));
        crate::driver::vault::VaultWakeHandle(&wake).notify();
    }
}

fn admit_recovery_unlock(
    operations: Query<
        (
            Entity,
            &VaultOperationRequest<VaultUnlockRecoveryKeyRequest>,
        ),
        Added<ReadyVaultOperation>,
    >,
    mut namespaces: Query<
        (
            Entity,
            &KeyNamespace,
            &Generation<VaultNamespace>,
            &mut KeyAdmission,
            &AcceptedStorage,
        ),
        With<VaultRegistry>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, access, generation, mut admission, captured)) = namespaces.single_mut()
    else {
        return;
    };
    let wake = VaultWake::from_wake(wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let (keys, ingress) = super::super::key::KeyNamespacePort(access).open(
            namespace,
            generation.value,
            &mut admission,
            entity,
            wake.0.clone(),
        );
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                Operation::bundle("vault.unlock_recovery_key")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                ActiveVaultOperation,
                SyncActive,
                AcceptedStorage(storage),
                keys,
                ingress,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: false,
                    observe: false,
                    create: false,
                    store: true,
                },
                wake.clone(),
                RecoveryUnlockRequest(request.0.recovery_key.clone()),
                RecoveryUnlockMode,
                SyncPendingClaim,
            ));
        crate::driver::vault::VaultWakeHandle(&wake).notify();
    }
}

fn cancel(
    validity: SyncValidity,
    ops: Query<
        (
            Entity,
            &OperationTarget,
            &OperationTargetRevision,
            Option<&KeyCanceled>,
            Option<&SyncKeyLoan>,
            &VaultWake,
        ),
        (
            With<SyncActive>,
            Without<SyncCanceling>,
            Without<VaultOperationOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, target, accepted, canceled, loan, wake) in &ops {
        if validity.valid(target, accepted, canceled, loan) {
            continue;
        }
        commands.entity(entity).insert(SyncCanceling);
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn claim_repo(
    waiting: Query<
        (
            Entity,
            &AcceptedStorage,
            Has<RecoveryUnlockMode>,
            &VaultWake,
        ),
        (
            With<SyncPendingClaim>,
            Without<RepoClaim>,
            Without<SyncCanceling>,
        ),
    >,
    existing: Query<&RepoClaim>,
    mut commands: Commands,
) {
    let mut newly_claimed: Vec<RepoClaim> = Vec::new();
    for (entity, storage, recovery_unlock, wake) in &waiting {
        let claim = RepoClaim {
            root: storage.0.root().to_path_buf(),
            repository: storage.0.repository().to_path_buf(),
        };
        if existing
            .iter()
            .any(|other| crate::driver::vault::RepoClaimCheck(&claim).conflicts(other))
            || newly_claimed
                .iter()
                .any(|other| crate::driver::vault::RepoClaimCheck(&claim).conflicts(other))
        {
            continue;
        }
        newly_claimed.push(claim.clone());
        commands
            .entity(entity)
            .remove::<SyncPendingClaim>()
            .insert(claim);
        if recovery_unlock {
            commands.entity(entity).insert(RecoveryDecrypt);
        } else {
            commands.entity(entity).insert(SyncCheckRepo);
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn submit_recovery_decrypt(
    ops: Query<
        (Entity, &AcceptedStorage, &RecoveryUnlockRequest, &VaultWake),
        (
            With<RecoveryDecrypt>,
            Without<RecoveryDecryptTask>,
            Without<SyncCanceling>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, storage, request, wake) in &ops {
        let recovery = VaultRecovery::from_storage(&storage.0);
        let key_text = request.0.clone();
        let task = crate::driver::vault::VaultWakeHandle(wake)
            .spawn(move || recovery.decrypt_for_unlock(&key_text));
        commands.entity(entity).insert(RecoveryDecryptTask(task));
    }
}

fn drain_recovery_decrypt(
    mut ops: Query<
        (
            Entity,
            &KeyPort,
            &VaultWake,
            Has<SyncCanceling>,
            &mut RecoveryDecryptTask,
        ),
        With<RecoveryDecrypt>,
    >,
    mut commands: Commands,
    job_wake: Option<Res<JobWake>>,
) {
    for (entity, port, wake, canceling, mut task) in &mut ops {
        let Some(result) = TaskPoll(job_wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(RecoveryDecryptTask, RecoveryDecrypt)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match result {
            Ok((manifest, key, remote_files)) => {
                let request = commands
                    .spawn((
                        Operation::bundle("vault.key.store").unwrap().running(),
                        OperationRetained,
                        KeyRequester(port.origin),
                        VaultId(manifest.vault_id.clone()),
                        StoreKey(key),
                        StoreRequest,
                        EcsKeyRequest,
                    ))
                    .id();
                commands.entity(entity).insert((
                    SyncManifest(manifest),
                    SyncBaseline(BTreeMap::new()),
                    SyncRemoteFiles(remote_files),
                    SyncKeyRequest(request),
                    RecoveryStoreKey,
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(SyncActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error)));
            }
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}

fn drain_recovery_store(
    ops: Query<(Entity, &SyncKeyRequest, &VaultWake, Has<SyncCanceling>), With<RecoveryStoreKey>>,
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
            .remove::<(SyncKeyRequest, RecoveryStoreKey)>();
        if canceling {
            crate::driver::vault::VaultWakeHandle(wake).notify();
            continue;
        }
        match &outcome.result {
            Ok(key) => {
                commands.entity(entity).insert((
                    SyncKeyLoan {
                        key: Zeroizing::new(key.to_vec()),
                        owner: outcome.owner,
                        generation: outcome.generation,
                    },
                    SyncCollectBefore,
                ));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(SyncActive, RepoClaim)>()
                    .insert(VaultOperationOutcome(Err(error.clone())));
            }
        }
        crate::driver::vault::VaultWakeHandle(wake).notify();
    }
}
