use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    AtGeneration, Cwd, EntityTarget, Generation, OperationBundle, OperationRetained,
    OperationTarget,
};
use zeroize::Zeroizing;

use super::call::GenerateTask;
use crate::storage::keys::LOCKED;
use crate::storage::keys::port::KeyIngress;

use super::super::{VaultRegistry, VaultStatusProjection};
use super::{
    CreateKey, GenerateReady, KeyAdmission, KeyAuthority, KeyCanceled, KeyLoading, KeyManifest,
    KeyNamespace, KeyOutcome, KeyPhase, KeyPort, KeyReply, KeyRequester, KeyWaiting, LoadKey,
    LockCutoff, LockVault, Locked, ObserveKey, ObserveReady, PendingKeyOutcome, ReadReady,
    RepositoryDirectory, StoreBuffer, StoreKey, StoreReady, UnlockedKey, VaultId, VaultKey,
    VaultNamespace,
};

pub(super) struct AdmitPlugin;

impl Plugin for AdmitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                lock.run_if(on_message::<LockVault>),
                retire_namespaces,
                retire_requests,
                receive_load.run_if(any_with_component::<KeyIngress>),
                receive_observe.run_if(any_with_component::<KeyIngress>),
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

fn lock(
    mut requests: MessageReader<LockVault>,
    mut owners: Query<
        (
            &EntityTarget<KeyNamespace>,
            &mut Generation<VaultKey>,
            Option<&LockCutoff>,
        ),
        With<VaultKey>,
    >,
    mut namespaces: Query<(&KeyAdmission, Option<&mut VaultRegistry>), With<KeyNamespace>>,
    mut commands: Commands,
) {
    for LockVault(owner) in requests.read() {
        let Ok((target, mut generation, existing_cutoff)) = owners.get_mut(*owner) else {
            continue;
        };
        let namespace = vmux_ecs::EntityTargetOps(*target).entity();
        let admission = if let Ok((admission, registry)) = namespaces.get_mut(namespace) {
            if let Some(mut registry) = registry {
                registry.dirty = true;
                registry.loaded = false;
                registry.generation = registry.generation.wrapping_add(1);
            }
            commands.entity(namespace).remove::<VaultStatusProjection>();
            admission.0
        } else {
            0
        };
        let cutoff = existing_cutoff.map_or(admission, |existing| existing.0.max(admission));
        {
            let g = &mut generation;
            g.value = g.value.saturating_add(1);
            g.value
        };
        commands
            .entity(*owner)
            .remove::<UnlockedKey>()
            .insert((Locked, LockCutoff(cutoff)));
    }
}

fn retire_namespaces(
    mut namespaces: Query<(Entity, Ref<KeyNamespace>, &mut Generation<VaultNamespace>)>,
    manifests: Query<(Entity, Ref<KeyManifest>)>,
    keys: Query<
        (
            Entity,
            &EntityTarget<KeyNamespace>,
            &VaultId,
            &AtGeneration<VaultNamespace>,
        ),
        With<VaultKey>,
    >,
    mut commands: Commands,
) {
    for (_, access, mut generation) in &mut namespaces {
        if access.is_changed() && !access.is_added() {
            {
                let g = &mut generation;
                g.value = g.value.saturating_add(1);
                g.value
            };
        }
    }
    for (namespace, manifest) in &manifests {
        if !manifest.is_changed() {
            continue;
        }
        for (entity, target, vault_id, _) in &keys {
            if vmux_ecs::EntityTargetOps(*target).entity() == namespace && vault_id.0 != manifest.0
            {
                commands.entity(entity).despawn();
            }
        }
    }
    for (entity, target, _, accepted) in &keys {
        let alive = namespaces
            .get(vmux_ecs::EntityTargetOps(*target).entity())
            .is_ok_and(|(_, _, generation)| {
                vmux_ecs::AtGenerationOps(*accepted).matches(*generation)
            });
        if !alive {
            commands.entity(entity).despawn();
        }
    }
}

fn retire_requests(
    authority: KeyAuthority,
    ports: Query<(&KeyPort, &KeyCanceled)>,
    requests: Query<
        Entity,
        (
            With<KeyRequester>,
            Without<PendingKeyOutcome>,
            Without<KeyOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (port, canceled) in &ports {
        if !authority.origin_valid(port.origin) {
            canceled.0.store(true, Ordering::Release);
        }
    }
    for entity in &requests {
        if !authority.request_valid(entity) {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
        }
    }
}

fn receive_load(ingress: Query<&KeyIngress>, mut commands: Commands) {
    for ingress in &ingress {
        for request in ingress.load.try_iter() {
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

fn receive_observe(ingress: Query<&KeyIngress>, mut commands: Commands) {
    for ingress in &ingress {
        for request in ingress.observe.try_iter() {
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
    authority: KeyAuthority,
    requests: Query<
        (Entity, &KeyRequester, &VaultId),
        (Without<EntityTarget<VaultKey>>, Without<PendingKeyOutcome>),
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
    namespace_dirs: Query<(Option<&Cwd>, Option<&RepositoryDirectory>), With<KeyNamespace>>,
    mut commands: Commands,
) {
    let mut created: BTreeMap<(Entity, String), Entity> = BTreeMap::new();
    for (entity, requester, vault_id) in &requests {
        let origin = requester.0;
        if vault_id.0.is_empty() || !authority.request_valid(entity) {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key request refused".to_string()
            )));
            continue;
        }
        let existing = existing_owners.iter().find(|(_, id, target, _)| {
            id.0 == vault_id.0 && vmux_ecs::EntityTargetOps(**target).entity() == origin.namespace
        });
        let (owner, cutoff) = match existing {
            Some((owner, _, _, cutoff)) => (owner, cutoff.map(|c| c.0)),
            None => {
                let key = (origin.namespace, vault_id.0.clone());
                let owner = match created.get(&key) {
                    Some(&owner) => owner,
                    None => {
                        let (cwd, repository) = namespace_dirs
                            .get(origin.namespace)
                            .map(|(cwd, repository)| {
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
    authority: KeyAuthority,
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
    owners: Query<(Option<&UnlockedKey>, Has<Locked>, Option<&KeyLoading>), With<VaultKey>>,
    mut commands: Commands,
) {
    let mut spawned_jobs: BTreeMap<Entity, Entity> = BTreeMap::new();
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target, observing) in &requests {
        let owner = vmux_ecs::EntityTargetOps(*target).entity();
        let Ok((unlocked, locked, loading)) = owners.get(owner) else {
            continue;
        };
        if let Some(key) = unlocked {
            commands
                .entity(entity)
                .insert(PendingKeyOutcome(Ok(Zeroizing::new(key.0.to_vec()))));
            continue;
        }
        if observing && locked {
            commands.entity(entity).insert(PendingKeyOutcome::locked());
            continue;
        }
        if let Some(&job) = spawned_jobs.get(&owner) {
            commands.entity(entity).insert(KeyWaiting(job));
            continue;
        }
        if let Some(loading) = loading {
            let job = loading.0;
            if authority
                .ios
                .get(job)
                .is_ok_and(|io| authority.io_current(io))
            {
                commands.entity(entity).insert(KeyWaiting(job));
            }
            continue;
        }
        let Some(io) = authority.io_capture(requester.0, owner) else {
            continue;
        };
        if authority.io_claimed(&io.path) || claimed_paths.contains(&io.path) {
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
    authority: KeyAuthority,
    requests: Query<
        (Entity, &KeyRequester, &EntityTarget<VaultKey>),
        (
            With<CreateKey>,
            Without<KeyWaiting>,
            Without<PendingKeyOutcome>,
        ),
    >,
    owners: Query<Option<&KeyLoading>, With<VaultKey>>,
    create_jobs: Query<(), Or<(With<GenerateReady>, With<GenerateTask>, With<StoreBuffer>)>>,
    mut commands: Commands,
) {
    let mut spawned_jobs: BTreeMap<Entity, Entity> = BTreeMap::new();
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target) in &requests {
        let owner = vmux_ecs::EntityTargetOps(*target).entity();
        if let Some(&job) = spawned_jobs.get(&owner) {
            commands.entity(entity).insert(KeyWaiting(job));
            continue;
        }
        if let Ok(Some(loading)) = owners.get(owner) {
            if create_jobs.get(loading.0).is_ok()
                && authority
                    .ios
                    .get(loading.0)
                    .is_ok_and(|io| authority.io_current(io))
            {
                commands.entity(entity).insert(KeyWaiting(loading.0));
            }
            continue;
        }
        let Some(mut io) = authority.io_capture(requester.0, owner) else {
            continue;
        };
        if authority.io_claimed(&io.path) || claimed_paths.contains(&io.path) {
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
    authority: KeyAuthority,
    requests: Query<
        (Entity, &KeyRequester, &EntityTarget<VaultKey>, &StoreKey),
        (Without<KeyWaiting>, Without<PendingKeyOutcome>),
    >,
    mut commands: Commands,
) {
    let mut claimed_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for (entity, requester, target, store_key) in &requests {
        let owner = vmux_ecs::EntityTargetOps(*target).entity();
        let Some(mut io) = authority.io_capture(requester.0, owner) else {
            continue;
        };
        if authority.io_claimed(&io.path) || claimed_paths.contains(&io.path) {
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
