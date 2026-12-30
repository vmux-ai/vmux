use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AtGeneration, AtGenerationOps, EntityTarget, EntityTargetOps, Generation};

use super::super::{VaultRegistry, VaultStatusProjection};
use super::{
    CreateKey, KeyAdmission, KeyCanceled, KeyManifest, KeyNamespace, KeyOutcome, KeyPermissions,
    KeyPhase, KeyPort, KeyRequester, LoadKey, LockCutoff, LockVault, Locked, ObserveKey,
    PendingKeyOutcome, StoreKeyPending, UnlockedKey, VaultId, VaultKey, VaultNamespace,
};

pub(super) struct RetirePlugin;

impl Plugin for RetirePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (lock, namespaces, requests)
                .chain()
                .in_set(KeyPhase::Retire),
        );
    }
}

fn lock(
    mut requests: PopulatedMessageReader<LockVault>,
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
        let namespace = EntityTargetOps(*target).entity();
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
        generation.value = generation.value.saturating_add(1);
        commands
            .entity(*owner)
            .remove::<UnlockedKey>()
            .insert((Locked, LockCutoff(cutoff)));
    }
}

fn namespaces(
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
            generation.value = generation.value.saturating_add(1);
        }
    }
    for (namespace, manifest) in &manifests {
        if !manifest.is_changed() {
            continue;
        }
        for (entity, target, vault_id, _) in &keys {
            if EntityTargetOps(*target).entity() == namespace && vault_id.0 != manifest.0 {
                commands.entity(entity).despawn();
            }
        }
    }
    for (entity, target, _, accepted) in &keys {
        let alive = namespaces
            .get(EntityTargetOps(*target).entity())
            .is_ok_and(|(_, _, generation)| AtGenerationOps(*accepted).matches(*generation));
        if !alive {
            commands.entity(entity).despawn();
        }
    }
}

fn requests(
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<Option<&LockCutoff>, With<VaultKey>>,
    requests: Query<
        (
            Entity,
            &KeyRequester,
            Option<&EntityTarget<VaultKey>>,
            Has<LoadKey>,
            Has<ObserveKey>,
            Has<CreateKey>,
            Has<StoreKeyPending>,
        ),
        (Without<PendingKeyOutcome>, Without<KeyOutcome>),
    >,
    mut commands: Commands,
) {
    for (port, _, canceled) in &ports {
        let Some(canceled) = canceled else {
            continue;
        };
        let valid = !canceled.0.load(Ordering::Acquire)
            && namespaces
                .get(port.origin.namespace)
                .is_ok_and(|generation| generation.value == port.origin.generation);
        if !valid {
            canceled.0.store(true, Ordering::Release);
        }
    }
    for (entity, requester, target, is_load, is_observe, is_create, is_store) in &requests {
        let origin = requester.0;
        let port_ok = ports
            .get(origin.operation)
            .is_ok_and(|(port, permissions, canceled)| {
                port.origin == origin
                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                    && namespaces
                        .get(origin.namespace)
                        .is_ok_and(|generation| generation.value == origin.generation)
                    && ((is_load && permissions.load)
                        || (is_observe && permissions.observe)
                        || (is_create && permissions.create)
                        || (is_store && permissions.store))
            });
        let target_ok = target.is_none_or(|target| {
            owners
                .get(EntityTargetOps(*target).entity())
                .is_ok_and(|cutoff| !cutoff.is_some_and(|cutoff| origin.admission <= cutoff.0))
        });
        if !port_ok || !target_ok {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
        }
    }
}
