use super::super::key::{
    AcceptedStorage, EcsKeyCall, KeyAdmission, KeyCanceled, KeyNamespace, KeyOrigin, KeyOutcome,
    KeyPermissions, KeyPort, KeyPortIo, KeyRequester, StoreKey, StoreKeyPending, VaultId, VaultKey,
    VaultNamespace,
};
use super::super::process::{RepoClaim, VaultOperationOutcome, VaultWake};
use super::super::{
    KeyNamespaceRegistry, ReadyVaultOperation, VaultKeyNamespace, VaultOperationSpec,
    VaultStatusProjection,
};
use super::{
    PendingRecoveryUnlock, RecoveryDecrypt, RecoveryDecryptTask, RecoveryStoreKey,
    RecoveryUnlockMode, SyncActive, SyncBaseline, SyncCanceling, SyncCheckRepo, SyncCollectBefore,
    SyncKeyLoan, SyncKeyPending, SyncManifest, SyncPendingClaim, SyncPhase, SyncRemoteFiles,
};
use crate::state::{VaultSyncRequest, VaultUnlockRecoveryKeyRequest};
use crate::storage::{RemoteManifest, VaultRecovery};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use vmux_ecs::{
    Active, Generation, JobWake, OperationBundle, OperationRetained, OperationTarget,
    OperationTargetRevision, TaskPoll,
};
use zeroize::Zeroizing;

pub(super) struct IntakePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Admit,
    Recovery,
}

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Admit, Step::Recovery)
                .chain()
                .in_set(SyncPhase::Intake),
        )
        .add_systems(
            Update,
            (
                (admit, admit_recovery_unlock, cancel, claim_repo)
                    .chain()
                    .in_set(Step::Admit),
                (
                    submit_recovery_decrypt,
                    drain_recovery_decrypt,
                    drain_recovery_store,
                )
                    .chain()
                    .in_set(Step::Recovery),
            ),
        );
    }
}

fn admit(
    operations: Query<
        Entity,
        (
            With<VaultOperationSpec<VaultSyncRequest>>,
            Added<ReadyVaultOperation>,
        ),
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for entity in &operations {
        let storage = captured.0.clone();
        let Ok(mut admission) = admissions.get_mut(namespace) else {
            continue;
        };
        admission.0 = admission.0.wrapping_add(1).max(1);
        let KeyPortIo {
            port: keys,
            ingress,
        } = KeyPortIo::from((
            KeyOrigin {
                operation: entity,
                namespace,
                generation: generation.value,
                admission: admission.0,
            },
            wake.0.clone(),
        ));
        let canceled = Arc::new(AtomicBool::new(false));
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.sync").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                Active,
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn admit_recovery_unlock(
    operations: Query<
        (Entity, &VaultOperationSpec<VaultUnlockRecoveryKeyRequest>),
        Added<ReadyVaultOperation>,
    >,
    namespaces: Query<VaultKeyNamespace, KeyNamespaceRegistry>,
    mut admissions: Query<&mut KeyAdmission, With<KeyNamespace>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(ns) = namespaces.single() else {
        return;
    };
    let (namespace, generation, captured) = (ns.entity, ns.generation, ns.storage);
    let wake = VaultWake::from(job_wake.as_deref());
    for (entity, request) in &operations {
        let storage = captured.0.clone();
        let Ok(mut admission) = admissions.get_mut(namespace) else {
            continue;
        };
        admission.0 = admission.0.wrapping_add(1).max(1);
        let KeyPortIo {
            port: keys,
            ingress,
        } = KeyPortIo::from((
            KeyOrigin {
                operation: entity,
                namespace,
                generation: generation.value,
                admission: admission.0,
            },
            wake.0.clone(),
        ));
        commands.entity(namespace).remove::<VaultStatusProjection>();
        commands
            .entity(entity)
            .remove::<ReadyVaultOperation>()
            .insert((
                OperationBundle::named("vault.unlock_recovery_key").running(),
                OperationRetained,
                OperationTarget::new(namespace),
                OperationTargetRevision(generation.value),
                Active,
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
                PendingRecoveryUnlock(request.0.recovery_key.clone()),
                RecoveryUnlockMode,
                SyncPendingClaim,
            ));
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn cancel(
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    keys: Query<&Generation<VaultKey>, With<VaultKey>>,
    ops: Populated<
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
        if valid {
            continue;
        }
        commands.entity(entity).insert(SyncCanceling);
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
            .chain(&newly_claimed)
            .any(|other| claim.root == other.root || claim.repository == other.repository)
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn submit_recovery_decrypt(
    ops: Populated<
        (Entity, &AcceptedStorage, &PendingRecoveryUnlock, &VaultWake),
        (
            With<RecoveryDecrypt>,
            Without<RecoveryDecryptTask>,
            Without<SyncCanceling>,
        ),
    >,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, storage, request, wake) in &ops {
        let recovery = VaultRecovery::from(&storage.0);
        let key_text = request.0.clone();
        let task = RecoveryDecryptTask::from((wake, job_wake.as_deref(), move || {
            let mut key = Zeroizing::new(Vec::new());
            let mut remote_files = BTreeMap::new();
            let manifest = RemoteManifest::try_from((
                &recovery,
                key_text.as_str(),
                &mut key,
                &mut remote_files,
            ))?;
            Ok((manifest, key, remote_files))
        }));
        commands.entity(entity).insert(task);
    }
}

fn drain_recovery_decrypt(
    mut ops: Populated<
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
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
            continue;
        }
        match result {
            Ok((manifest, key, remote_files)) => {
                let request = commands
                    .spawn((
                        OperationBundle::named("vault.key.store").running(),
                        OperationRetained,
                        KeyRequester(port.origin),
                        VaultId(manifest.vault_id.clone()),
                        StoreKey(key),
                        StoreKeyPending,
                        EcsKeyCall,
                    ))
                    .id();
                commands.entity(entity).insert((
                    SyncManifest(manifest),
                    SyncBaseline(BTreeMap::new()),
                    SyncRemoteFiles(remote_files),
                    SyncKeyPending(request),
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}

fn drain_recovery_store(
    ops: Populated<
        (Entity, &SyncKeyPending, &VaultWake, Has<SyncCanceling>),
        With<RecoveryStoreKey>,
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
            .remove::<(SyncKeyPending, RecoveryStoreKey)>();
        if canceling {
            wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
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
        wake.0.as_ref().unwrap_or(Waker::noop()).wake_by_ref();
    }
}
