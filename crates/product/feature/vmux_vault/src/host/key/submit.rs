use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, EntityTargetOps, Generation};
use zeroize::Zeroizing;

use super::call::{GenerateTask, NativeCall, ObserveTask, ReadTask, StoreTask};
use super::{
    CreateKey, GenerateReady, KeyCanceled, KeyIo, KeyNamespace, KeyPermissions, KeyPhase, KeyPort,
    KeyRequester, KeyWaiting, LoadKey, LockCutoff, ObserveKey, ObserveReady, PendingKeyOutcome,
    ReadReady, StoreBuffer, StoreKeyPending, StoreReady, VaultKey, VaultNamespace,
};
use crate::platform::{GeneratedVaultKey, VaultKeyObserved, VaultKeyRead, VaultKeyWritten};

pub(super) struct SubmitPlugin;

impl Plugin for SubmitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                read.run_if(any_with_component::<ReadReady>),
                observe.run_if(any_with_component::<ObserveReady>),
                generate.run_if(any_with_component::<GenerateReady>),
                store.run_if(any_with_component::<StoreReady>),
            )
                .chain()
                .in_set(KeyPhase::Submit),
        );
    }
}

fn read(
    jobs: Populated<(Entity, &KeyIo), With<ReadReady>>,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<(&Generation<VaultKey>, Option<&LockCutoff>), With<VaultKey>>,
    requests: Query<(
        &KeyRequester,
        Option<&EntityTarget<VaultKey>>,
        Option<&KeyWaiting>,
        Has<LoadKey>,
        Has<ObserveKey>,
        Has<CreateKey>,
        Has<StoreKeyPending>,
    )>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<ReadReady>();
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners
                .get(io.owner)
                .is_ok_and(|(g, _)| g.value == io.generation);
        let accepted = current
            && requests.iter().any(
                |(req, target, waiting, is_load, is_observe, is_create, is_store)| {
                    waiting.is_some_and(|w| w.0 == entity)
                        && ports
                            .get(req.0.operation)
                            .is_ok_and(|(port, perms, canceled)| {
                                port.origin == req.0
                                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                                    && namespaces
                                        .get(req.0.namespace)
                                        .is_ok_and(|g| g.value == req.0.generation)
                                    && ((is_load && perms.load)
                                        || (is_observe && perms.observe)
                                        || (is_create && perms.create)
                                        || (is_store && perms.store))
                            })
                        && target.is_none_or(|t| {
                            owners
                                .get(EntityTargetOps(*t).entity())
                                .is_ok_and(|(_, c)| {
                                    !c.is_some_and(|cutoff| req.0.admission <= cutoff.0)
                                })
                        })
                },
            );
        if !accepted {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::from((wake, move || {
            VaultKeyRead::try_from((&io.access, io.vault_id.as_str())).map(|key| key.0)
        }));
        commands.entity(entity).insert(ReadTask(call));
    }
}

fn observe(
    jobs: Populated<(Entity, &KeyIo), With<ObserveReady>>,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<(&Generation<VaultKey>, Option<&LockCutoff>), With<VaultKey>>,
    requests: Query<(
        &KeyRequester,
        Option<&EntityTarget<VaultKey>>,
        Option<&KeyWaiting>,
        Has<LoadKey>,
        Has<ObserveKey>,
        Has<CreateKey>,
        Has<StoreKeyPending>,
    )>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<ObserveReady>();
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners
                .get(io.owner)
                .is_ok_and(|(g, _)| g.value == io.generation);
        let accepted = current
            && requests.iter().any(
                |(req, target, waiting, is_load, is_observe, is_create, is_store)| {
                    waiting.is_some_and(|w| w.0 == entity)
                        && ports
                            .get(req.0.operation)
                            .is_ok_and(|(port, perms, canceled)| {
                                port.origin == req.0
                                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                                    && namespaces
                                        .get(req.0.namespace)
                                        .is_ok_and(|g| g.value == req.0.generation)
                                    && ((is_load && perms.load)
                                        || (is_observe && perms.observe)
                                        || (is_create && perms.create)
                                        || (is_store && perms.store))
                            })
                        && target.is_none_or(|t| {
                            owners
                                .get(EntityTargetOps(*t).entity())
                                .is_ok_and(|(_, c)| {
                                    !c.is_some_and(|cutoff| req.0.admission <= cutoff.0)
                                })
                        })
                },
            );
        if !accepted {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::from((wake, move || {
            VaultKeyObserved::try_from((&io.access, io.vault_id.as_str())).map(|key| key.0)
        }));
        commands.entity(entity).insert(ObserveTask(call));
    }
}

fn generate(
    jobs: Populated<(Entity, &KeyIo), With<GenerateReady>>,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<(&Generation<VaultKey>, Option<&LockCutoff>), With<VaultKey>>,
    requests: Query<(
        &KeyRequester,
        Option<&EntityTarget<VaultKey>>,
        Option<&KeyWaiting>,
        Has<CreateKey>,
        Has<StoreKeyPending>,
    )>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<GenerateReady>();
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners
                .get(io.owner)
                .is_ok_and(|(g, _)| g.value == io.generation);
        let accepted = current
            && requests
                .iter()
                .any(|(req, target, waiting, is_create, is_store)| {
                    waiting.is_some_and(|w| w.0 == entity)
                        && ports
                            .get(req.0.operation)
                            .is_ok_and(|(port, perms, canceled)| {
                                port.origin == req.0
                                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                                    && namespaces
                                        .get(req.0.namespace)
                                        .is_ok_and(|g| g.value == req.0.generation)
                                    && ((is_create && perms.create) || (is_store && perms.store))
                            })
                        && target.is_none_or(|t| {
                            owners
                                .get(EntityTargetOps(*t).entity())
                                .is_ok_and(|(_, c)| {
                                    !c.is_some_and(|cutoff| req.0.admission <= cutoff.0)
                                })
                        })
                });
        if !accepted {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::from((wake, move || {
            GeneratedVaultKey::try_from(&io.access).map(|key| key.0)
        }));
        commands.entity(entity).insert(GenerateTask(call));
    }
}

fn store(
    jobs: Populated<(Entity, &KeyIo, Option<&StoreBuffer>), With<StoreReady>>,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<(&Generation<VaultKey>, Option<&LockCutoff>), With<VaultKey>>,
    requests: Query<(
        &KeyRequester,
        Option<&EntityTarget<VaultKey>>,
        Option<&KeyWaiting>,
        Has<CreateKey>,
        Has<StoreKeyPending>,
    )>,
    mut commands: Commands,
) {
    for (entity, io, buffer) in &jobs {
        commands.entity(entity).remove::<StoreReady>();
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners
                .get(io.owner)
                .is_ok_and(|(g, _)| g.value == io.generation);
        let accepted = current
            && requests
                .iter()
                .any(|(req, target, waiting, is_create, is_store)| {
                    waiting.is_some_and(|w| w.0 == entity)
                        && ports
                            .get(req.0.operation)
                            .is_ok_and(|(port, perms, canceled)| {
                                port.origin == req.0
                                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                                    && namespaces
                                        .get(req.0.namespace)
                                        .is_ok_and(|g| g.value == req.0.generation)
                                    && ((is_create && perms.create) || (is_store && perms.store))
                            })
                        && target.is_none_or(|t| {
                            owners
                                .get(EntityTargetOps(*t).entity())
                                .is_ok_and(|(_, c)| {
                                    !c.is_some_and(|cutoff| req.0.admission <= cutoff.0)
                                })
                        })
                });
        if !accepted {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let Some(buffer) = buffer else {
            continue;
        };
        let key = Zeroizing::new(buffer.0.to_vec());
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::from((wake, move || {
            VaultKeyWritten::try_from((&io.access, io.vault_id.as_str(), key.as_slice()))
                .map(|receipt| receipt.0)
        }));
        commands.entity(entity).insert(StoreTask(call));
    }
}
