use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, EntityTargetOps, Generation};
use zeroize::Zeroizing;

use super::call::{GenerateTask, ObserveTask, ReadTask, StoreTask};
use crate::storage::keys::LOCKED;

use super::{
    CreateKey, EcsKeyCall, KeyCanceled, KeyIo, KeyLoading, KeyNamespace, KeyOutcome,
    KeyPermissions, KeyPhase, KeyPort, KeyReply, KeyRequester, KeyWaiting, LoadKey, LockCutoff,
    Locked, ObserveKey, PendingKeyOutcome, StoreBuffer, StoreKeyPending, StoreReady, UnlockedKey,
    VaultKey, VaultNamespace,
};

pub(super) struct ExecutePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Drain,
    Settle,
}

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Step::Drain, Step::Settle)
                .chain()
                .in_set(KeyPhase::Execute),
        )
        .add_systems(
            Update,
            (
                (
                    drain_read.run_if(any_with_component::<ReadTask>),
                    drain_observe.run_if(any_with_component::<ObserveTask>),
                    drain_generate.run_if(any_with_component::<GenerateTask>),
                    drain_store.run_if(any_with_component::<StoreTask>),
                )
                    .chain()
                    .in_set(Step::Drain),
                (
                    adopt_jobs.run_if(any_with_component::<PendingKeyOutcome>),
                    deliver_replies.run_if(any_with_component::<PendingKeyOutcome>),
                    cleanup.run_if(any_with_component::<KeyWaiting>),
                )
                    .chain()
                    .in_set(Step::Settle),
            ),
        );
    }
}

fn drain_read(mut jobs: Populated<(Entity, &mut ReadTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut jobs {
        let Some(result) = Option::from(super::NativeCallPoll(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<ReadTask>()
            .insert(PendingKeyOutcome(result));
    }
}

fn drain_observe(
    mut jobs: Populated<(Entity, &KeyIo, &mut ObserveTask)>,
    waiting_loads: Query<(Entity, &KeyWaiting), With<LoadKey>>,
    mut commands: Commands,
) {
    for (entity, io, mut task) in &mut jobs {
        let Some(result) = Option::from(super::NativeCallPoll(&mut task.0)) else {
            continue;
        };
        commands.entity(entity).remove::<ObserveTask>();
        let result = match result {
            Ok(Some(key)) => Ok(key),
            Ok(None) => Err(LOCKED.to_string()),
            Err(e) => Err(e),
        };
        if result.is_err() {
            for (request, waiting) in &waiting_loads {
                if waiting.0 == entity {
                    commands.entity(request).remove::<KeyWaiting>();
                    if let Some(wake) = &io.wake {
                        wake.wake_by_ref();
                    }
                }
            }
        }
        commands.entity(entity).insert(PendingKeyOutcome(result));
    }
}

fn drain_generate(
    mut jobs: Populated<(Entity, &KeyIo, &mut GenerateTask)>,
    mut commands: Commands,
) {
    for (entity, io, mut task) in &mut jobs {
        let Some(result) = Option::from(super::NativeCallPoll(&mut task.0)) else {
            continue;
        };
        commands.entity(entity).remove::<GenerateTask>();
        match result {
            Ok(key) => {
                commands
                    .entity(entity)
                    .insert((StoreBuffer(key), StoreReady));
                if let Some(wake) = &io.wake {
                    wake.wake_by_ref();
                }
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(PendingKeyOutcome(Err(error)));
            }
        }
    }
}

fn drain_store(
    mut jobs: Populated<(Entity, &KeyIo, Option<&StoreBuffer>, &mut StoreTask)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<&Generation<VaultKey>, With<VaultKey>>,
    mut commands: Commands,
) {
    for (entity, io, buffer, mut task) in &mut jobs {
        let Some(result) = Option::from(super::NativeCallPoll(&mut task.0)) else {
            continue;
        };
        commands.entity(entity).remove::<(StoreTask, StoreBuffer)>();
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners.get(io.owner).is_ok_and(|g| g.value == io.generation);
        let result = match result {
            Ok(receipt) => {
                if receipt.created && !current {
                    tracing::warn!("Retired Vault key creation retained its durable file");
                }
                match buffer {
                    Some(buffer) => Ok(Zeroizing::new(buffer.0.to_vec())),
                    None => Err("Vault key write lost its accepted input".to_string()),
                }
            }
            Err(error) => Err(error),
        };
        commands.entity(entity).insert(PendingKeyOutcome(result));
    }
}

fn adopt_jobs(
    jobs: Populated<(Entity, &KeyIo, &PendingKeyOutcome)>,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<
        (
            &Generation<VaultKey>,
            Option<&LockCutoff>,
            Option<&KeyLoading>,
        ),
        With<VaultKey>,
    >,
    requests: Query<(
        Entity,
        &KeyRequester,
        Option<&EntityTarget<VaultKey>>,
        Option<&KeyWaiting>,
        Has<LoadKey>,
        Has<ObserveKey>,
        Has<CreateKey>,
        Has<StoreKeyPending>,
        Has<PendingKeyOutcome>,
    )>,
    mut commands: Commands,
) {
    let has_pending = requests
        .iter()
        .any(|(_, _, _, waiting, _, _, _, _, has_outcome)| waiting.is_none() && !has_outcome);
    for (job, io, result) in &jobs {
        let current = namespaces
            .get(io.namespace)
            .is_ok_and(|g| g.value == io.namespace_generation)
            && owners
                .get(io.owner)
                .is_ok_and(|(g, ..)| g.value == io.generation);
        let active = current
            && requests.iter().any(
                |(_, req, target, waiting, is_load, is_observe, is_create, is_store, _)| {
                    waiting.is_some_and(|w| w.0 == job)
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
                                .is_ok_and(|(_, c, _)| {
                                    !c.is_some_and(|cutoff| req.0.admission <= cutoff.0)
                                })
                        })
                },
            );
        let outcome = if active {
            match &result.0 {
                Ok(key) => Ok(Zeroizing::new(key.to_vec())),
                Err(error) => Err(error.clone()),
            }
        } else {
            Err("Vault key operation retired".to_string())
        };
        if let Ok(key) = &outcome {
            commands
                .entity(io.owner)
                .remove::<Locked>()
                .insert(UnlockedKey(Zeroizing::new(key.to_vec())));
        }
        if owners
            .get(io.owner)
            .ok()
            .and_then(|(_, _, loading)| loading)
            .is_some_and(|loading| loading.0 == job)
        {
            commands.entity(io.owner).remove::<KeyLoading>();
        }
        for (entity, _, _, link, ..) in &requests {
            if link.is_none_or(|link| link.0 != job) {
                continue;
            }
            let reply = match &outcome {
                Ok(key) => Ok(Zeroizing::new(key.to_vec())),
                Err(error) => Err(error.clone()),
            };
            commands.entity(entity).insert(PendingKeyOutcome(reply));
        }
        commands.entity(job).despawn();
        if has_pending && let Some(wake) = &io.wake {
            wake.wake_by_ref();
        }
    }
}

fn deliver_replies(
    finished: Populated<
        (
            Entity,
            &KeyRequester,
            &PendingKeyOutcome,
            Option<&EntityTarget<VaultKey>>,
            Option<&KeyReply>,
            Has<EcsKeyCall>,
            Has<LoadKey>,
            Has<ObserveKey>,
            Has<CreateKey>,
            Has<StoreKeyPending>,
        ),
        (Without<KeyIo>, Without<KeyOutcome>),
    >,
    ports: Query<(&KeyPort, &KeyPermissions, Option<&KeyCanceled>)>,
    namespaces: Query<&Generation<VaultNamespace>, With<KeyNamespace>>,
    owners: Query<(&Generation<VaultKey>, Option<&LockCutoff>), With<VaultKey>>,
    mut commands: Commands,
) {
    for (
        entity,
        requester,
        result,
        target,
        key_reply,
        ecs_request,
        is_load,
        is_observe,
        is_create,
        is_store,
    ) in &finished
    {
        let origin = requester.0;
        let valid = ports
            .get(origin.operation)
            .is_ok_and(|(port, perms, canceled)| {
                port.origin == origin
                    && !canceled.is_some_and(|c| c.0.load(Ordering::Acquire))
                    && namespaces
                        .get(origin.namespace)
                        .is_ok_and(|g| g.value == origin.generation)
                    && ((is_load && perms.load)
                        || (is_observe && perms.observe)
                        || (is_create && perms.create)
                        || (is_store && perms.store))
            })
            && target.is_none_or(|t| {
                owners
                    .get(EntityTargetOps(*t).entity())
                    .is_ok_and(|(_, cutoff)| !cutoff.is_some_and(|c| origin.admission <= c.0))
            });
        let outcome = if valid {
            match &result.0 {
                Ok(key) => Ok(Zeroizing::new(key.to_vec())),
                Err(error) => Err(error.clone()),
            }
        } else {
            Err("Vault key operation retired".to_string())
        };
        if let Some(reply) = key_reply {
            let _ = reply.0.send(outcome);
            commands.entity(entity).despawn();
        } else if ecs_request {
            let owner = target.map(|t| EntityTargetOps(*t).entity());
            let generation = owner.and_then(|o| owners.get(o).ok().map(|(g, _)| g.value));
            commands
                .entity(entity)
                .remove::<PendingKeyOutcome>()
                .insert(KeyOutcome {
                    result: outcome,
                    owner,
                    generation,
                });
        } else {
            commands.entity(entity).despawn();
        }
    }
}

fn cleanup(
    waiting: Query<
        (Entity, &KeyWaiting),
        (
            With<KeyRequester>,
            Without<PendingKeyOutcome>,
            Without<KeyOutcome>,
        ),
    >,
    ios: Query<(), With<KeyIo>>,
    mut commands: Commands,
) {
    for (entity, link) in &waiting {
        if ios.get(link.0).is_err() {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
        }
    }
}
