use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    AtGeneration, Cwd, EntityTarget, EntityTargetOps, Generation, OperationBundle,
    OperationRetained, OperationTarget,
};
use zeroize::Zeroizing;

use super::call::GenerateTask;
use crate::storage::keys::LOCKED;
use crate::storage::keys::port::KeyIngress;

use super::{
    CreateKey, GenerateReady, KeyCanceled, KeyIo, KeyLoading, KeyNamespace, KeyPermissions,
    KeyPhase, KeyPort, KeyReply, KeyRequester, KeyWaiting, LoadKey, LockCutoff, Locked, ObserveKey,
    ObserveReady, PendingKeyOutcome, ReadReady, RepositoryDirectory, StoreBuffer, StoreKey,
    StoreKeyPending, StoreReady, UnlockedKey, VaultId, VaultKey, VaultNamespace,
};

pub(super) struct AdmitPlugin;

impl Plugin for AdmitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                receive_load,
                receive_observe,
                materialize.run_if(any_with_component::<KeyRequester>),
                reads.run_if(
                    any_with_component::<LoadKey>.or_else(any_with_component::<ObserveKey>),
                ),
                creates.run_if(any_with_component::<CreateKey>),
                stores.run_if(any_with_component::<StoreKey>),
            )
                .chain()
                .in_set(KeyPhase::Admit),
        );
    }
}

fn receive_load(ingress: Populated<&KeyIngress>, mut commands: Commands) {
    for ingress in &ingress {
        for request in ingress.load.drain() {
            commands.spawn((
                OperationBundle::try_new("vault.key.load")
                    .unwrap()
                    .running(),
                OperationRetained,
                KeyRequester(request.origin),
                VaultId(request.vault_id),
                KeyReply(request.reply),
                LoadKey,
            ));
        }
    }
}

fn receive_observe(ingress: Populated<&KeyIngress>, mut commands: Commands) {
    for ingress in &ingress {
        for request in ingress.observe.drain() {
            commands.spawn((
                OperationBundle::try_new("vault.key.observe")
                    .unwrap()
                    .running(),
                OperationRetained,
                KeyRequester(request.origin),
                VaultId(request.vault_id),
                KeyReply(request.reply),
                ObserveKey,
            ));
        }
    }
}

fn materialize(
    requests: Query<
        (
            Entity,
            &KeyRequester,
            &VaultId,
            Has<LoadKey>,
            Has<ObserveKey>,
            Has<CreateKey>,
            Has<StoreKeyPending>,
        ),
        (Without<EntityTarget<VaultKey>>, Without<PendingKeyOutcome>),
    >,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<
        (
            &Generation<VaultNamespace>,
            Option<&Cwd>,
            Option<&RepositoryDirectory>,
        ),
        With<KeyNamespace>,
    >,
    existing_owners: Query<
        (
            Entity,
            &VaultId,
            &EntityTarget<KeyNamespace>,
            Option<&LockCutoff>,
        ),
        With<VaultKey>,
    >,
    mut commands: Commands,
) {
    let mut created: BTreeMap<(Entity, String), Entity> = BTreeMap::new();
    for (entity, requester, vault_id, is_load, is_observe, is_create, is_store) in &requests {
        let origin = requester.0;
        let valid = !vault_id.0.is_empty()
            && ports
                .get(origin.operation)
                .is_ok_and(|(port, permissions, canceled)| {
                    port.origin == origin
                        && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                        && namespaces
                            .get(origin.namespace)
                            .is_ok_and(|(generation, ..)| generation.value == origin.generation)
                        && ((is_load && permissions.load)
                            || (is_observe && permissions.observe)
                            || (is_create && permissions.create)
                            || (is_store && permissions.store))
                });
        if !valid {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key request refused".to_string()
            )));
            continue;
        }
        let existing = existing_owners.iter().find(|(_, id, target, _)| {
            id.0 == vault_id.0 && EntityTargetOps(**target).entity() == origin.namespace
        });
        let (owner, cutoff) = match existing {
            Some((owner, _, _, cutoff)) => (owner, cutoff.map(|c| c.0)),
            None => {
                let key = (origin.namespace, vault_id.0.clone());
                let owner = match created.get(&key) {
                    Some(&owner) => owner,
                    None => {
                        let (cwd, repository) = namespaces
                            .get(origin.namespace)
                            .map(|(_, cwd, repository)| {
                                (
                                    cwd.map(|c| c.0.clone()).unwrap_or_default(),
                                    repository.map(|r| r.0.clone()).unwrap_or_default(),
                                )
                            })
                            .unwrap_or_default();
                        let owner = commands
                            .spawn((
                                Name::new("Vault key"),
                                VaultKey,
                                VaultId(vault_id.0.clone()),
                                Cwd(cwd),
                                RepositoryDirectory(repository),
                                EntityTarget::<KeyNamespace>::new(origin.namespace),
                                AtGeneration::<VaultNamespace>::new(origin.generation),
                                Generation::<VaultKey>::default(),
                            ))
                            .id();
                        created.insert(key, owner);
                        owner
                    }
                };
                (owner, None)
            }
        };
        if cutoff.is_some_and(|cutoff| origin.admission <= cutoff) {
            commands
                .entity(entity)
                .insert(PendingKeyOutcome(Err(LOCKED.to_string())));
            continue;
        }
        commands
            .entity(entity)
            .insert(EntityTarget::<VaultKey>::new(owner));
    }
}

fn reads(
    requests: Query<
        (
            Entity,
            &KeyRequester,
            &EntityTarget<VaultKey>,
            Has<ObserveKey>,
        ),
        (
            Or<(With<LoadKey>, With<ObserveKey>)>,
            Without<KeyWaiting>,
            Without<PendingKeyOutcome>,
        ),
    >,
    owners: Query<
        (
            &VaultId,
            &Generation<VaultKey>,
            Option<&UnlockedKey>,
            Has<Locked>,
            Option<&KeyLoading>,
        ),
        With<VaultKey>,
    >,
    namespaces: Query<(&KeyNamespace, &Generation<VaultNamespace>)>,
    ports: Query<&KeyPort>,
    ios: Query<&KeyIo>,
    mut commands: Commands,
) {
    let mut spawned_jobs: BTreeMap<Entity, Entity> = BTreeMap::new();
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target, observing) in &requests {
        let owner = EntityTargetOps(*target).entity();
        let Ok((vault_id, generation, unlocked, locked, loading)) = owners.get(owner) else {
            continue;
        };
        if let Some(key) = unlocked {
            commands
                .entity(entity)
                .insert(PendingKeyOutcome(Ok(Zeroizing::new(key.0.to_vec()))));
            continue;
        }
        if observing && locked {
            commands
                .entity(entity)
                .insert(PendingKeyOutcome(Err(LOCKED.to_string())));
            continue;
        }
        if let Some(&job) = spawned_jobs.get(&owner) {
            commands.entity(entity).insert(KeyWaiting(job));
            continue;
        }
        if let Some(loading) = loading {
            let job = loading.0;
            let current = ios.get(job).is_ok_and(|io| {
                namespaces
                    .get(io.namespace)
                    .is_ok_and(|(_, ns_gen)| ns_gen.value == io.namespace_generation)
                    && owners
                        .get(io.owner)
                        .is_ok_and(|(_, owner_gen, ..)| owner_gen.value == io.generation)
            });
            if current {
                commands.entity(entity).insert(KeyWaiting(job));
            }
            continue;
        }
        let origin = requester.0;
        let Ok((access, _)) = namespaces.get(origin.namespace) else {
            continue;
        };
        let Ok(port) = ports.get(origin.operation) else {
            continue;
        };
        let io = KeyIo {
            namespace: origin.namespace,
            namespace_generation: origin.generation,
            owner,
            generation: generation.value,
            path: access.0.path(&vault_id.0),
            vault_id: vault_id.0.clone(),
            access: access.0.clone(),
            wake: port.wake.clone(),
        };
        if ios.iter().any(|existing| existing.path == io.path) || claimed_paths.contains(&io.path) {
            continue;
        }
        claimed_paths.insert(io.path.clone());
        let job = commands
            .spawn((
                OperationBundle::try_new("vault.key.read")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(owner),
                io,
            ))
            .id();
        if observing {
            commands.entity(job).insert(ObserveReady);
        } else {
            commands.entity(job).insert(ReadReady);
        }
        spawned_jobs.insert(owner, job);
        commands.entity(owner).insert(KeyLoading(job));
        commands.entity(entity).insert(KeyWaiting(job));
    }
}

fn creates(
    requests: Query<
        (Entity, &KeyRequester, &EntityTarget<VaultKey>),
        (
            With<CreateKey>,
            Without<KeyWaiting>,
            Without<PendingKeyOutcome>,
        ),
    >,
    owners: Query<(&VaultId, &Generation<VaultKey>, Option<&KeyLoading>), With<VaultKey>>,
    create_jobs: Query<(), Or<(With<GenerateReady>, With<GenerateTask>, With<StoreBuffer>)>>,
    namespaces: Query<(&KeyNamespace, &Generation<VaultNamespace>)>,
    ports: Query<&KeyPort>,
    ios: Query<&KeyIo>,
    mut commands: Commands,
) {
    let mut spawned_jobs: BTreeMap<Entity, Entity> = BTreeMap::new();
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target) in &requests {
        let owner = EntityTargetOps(*target).entity();
        if let Some(&job) = spawned_jobs.get(&owner) {
            commands.entity(entity).insert(KeyWaiting(job));
            continue;
        }
        let Ok((vault_id, generation, loading)) = owners.get(owner) else {
            continue;
        };
        if let Some(loading) = loading {
            let current = create_jobs.get(loading.0).is_ok()
                && ios.get(loading.0).is_ok_and(|io| {
                    namespaces
                        .get(io.namespace)
                        .is_ok_and(|(_, ns_gen)| ns_gen.value == io.namespace_generation)
                        && owners
                            .get(io.owner)
                            .is_ok_and(|(_, owner_gen, _)| owner_gen.value == io.generation)
                });
            if current {
                commands.entity(entity).insert(KeyWaiting(loading.0));
            }
            continue;
        }
        let origin = requester.0;
        let Ok((access, _)) = namespaces.get(origin.namespace) else {
            continue;
        };
        let Ok(port) = ports.get(origin.operation) else {
            continue;
        };
        let mut io = KeyIo {
            namespace: origin.namespace,
            namespace_generation: origin.generation,
            owner,
            generation: generation.value,
            path: access.0.path(&vault_id.0),
            vault_id: vault_id.0.clone(),
            access: access.0.clone(),
            wake: port.wake.clone(),
        };
        if ios.iter().any(|existing| existing.path == io.path) || claimed_paths.contains(&io.path) {
            continue;
        }
        claimed_paths.insert(io.path.clone());
        io.generation = io.generation.saturating_add(1);
        commands
            .entity(owner)
            .remove::<UnlockedKey>()
            .insert(Generation::<VaultKey>::new(io.generation));
        let job = commands
            .spawn((
                OperationBundle::try_new("vault.key.generate")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(owner),
                io,
                GenerateReady,
            ))
            .id();
        spawned_jobs.insert(owner, job);
        commands.entity(owner).insert(KeyLoading(job));
        commands.entity(entity).insert(KeyWaiting(job));
    }
}

fn stores(
    requests: Query<
        (Entity, &KeyRequester, &EntityTarget<VaultKey>, &StoreKey),
        (Without<KeyWaiting>, Without<PendingKeyOutcome>),
    >,
    owners: Query<(&VaultId, &Generation<VaultKey>), With<VaultKey>>,
    namespaces: Query<&KeyNamespace>,
    ports: Query<&KeyPort>,
    ios: Query<&KeyIo>,
    mut commands: Commands,
) {
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target, store_key) in &requests {
        let owner = EntityTargetOps(*target).entity();
        let origin = requester.0;
        let Ok(access) = namespaces.get(origin.namespace) else {
            continue;
        };
        let Ok((vault_id, generation)) = owners.get(owner) else {
            continue;
        };
        let Ok(port) = ports.get(origin.operation) else {
            continue;
        };
        let mut io = KeyIo {
            namespace: origin.namespace,
            namespace_generation: origin.generation,
            owner,
            generation: generation.value,
            path: access.0.path(&vault_id.0),
            vault_id: vault_id.0.clone(),
            access: access.0.clone(),
            wake: port.wake.clone(),
        };
        if ios.iter().any(|existing| existing.path == io.path) || claimed_paths.contains(&io.path) {
            continue;
        }
        claimed_paths.insert(io.path.clone());
        io.generation = io.generation.saturating_add(1);
        commands
            .entity(owner)
            .remove::<UnlockedKey>()
            .insert(Generation::<VaultKey>::new(io.generation));
        let job = commands
            .spawn((
                OperationBundle::try_new("vault.key.write")
                    .unwrap()
                    .running(),
                OperationRetained,
                OperationTarget::new(owner),
                io,
                StoreBuffer(Zeroizing::new(store_key.0.to_vec())),
                StoreReady,
            ))
            .id();
        commands.entity(owner).insert(KeyLoading(job));
        commands
            .entity(entity)
            .remove::<StoreKey>()
            .insert(KeyWaiting(job));
    }
}
