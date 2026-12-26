use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::EntityTarget;
use zeroize::Zeroizing;

use super::call::{GenerateTask, NativeCall, ObserveTask, ReadTask, StoreTask};
use crate::storage::keys::LOCKED;

use super::{
    EcsKeyCall, GenerateReady, KeyAuthority, KeyIo, KeyLoading, KeyOutcome, KeyPhase, KeyReply,
    KeyRequester, KeyWaiting, LoadKey, Locked, ObserveReady, PendingKeyOutcome, ReadReady,
    StoreBuffer, StoreReady, UnlockedKey, VaultKey,
};

pub(super) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_read.run_if(any_with_component::<ReadReady>),
                submit_observe.run_if(any_with_component::<ObserveReady>),
                submit_generate.run_if(any_with_component::<GenerateReady>),
                submit_store.run_if(any_with_component::<StoreReady>),
                drain_read.run_if(any_with_component::<ReadTask>),
                drain_observe.run_if(any_with_component::<ObserveTask>),
                drain_generate.run_if(any_with_component::<GenerateTask>),
                drain_store.run_if(any_with_component::<StoreTask>),
                adopt_jobs.run_if(any_with_component::<PendingKeyOutcome>),
                deliver_replies.run_if(any_with_component::<PendingKeyOutcome>),
                cleanup.run_if(any_with_component::<KeyWaiting>),
            )
                .chain()
                .in_set(KeyPhase::Execute),
        );
    }
}

fn submit_read(
    authority: KeyAuthority,
    jobs: Populated<(Entity, &KeyIo), With<ReadReady>>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<ReadReady>();
        if !authority.io_accepted(io, entity) {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::new(wake, move || io.access.read(&io.vault_id));
        commands.entity(entity).insert(ReadTask(call));
    }
}

fn submit_observe(
    authority: KeyAuthority,
    jobs: Populated<(Entity, &KeyIo), With<ObserveReady>>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<ObserveReady>();
        if !authority.io_accepted(io, entity) {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::new(wake, move || io.access.observe(&io.vault_id));
        commands.entity(entity).insert(ObserveTask(call));
    }
}

fn submit_generate(
    authority: KeyAuthority,
    jobs: Populated<(Entity, &KeyIo), With<GenerateReady>>,
    mut commands: Commands,
) {
    for (entity, io) in &jobs {
        commands.entity(entity).remove::<GenerateReady>();
        if !authority.io_accepted_write(io, entity) {
            commands.entity(entity).insert(PendingKeyOutcome(Err(
                "Vault key operation retired".to_string()
            )));
            continue;
        }
        let io = io.clone();
        let wake = io.wake.clone();
        let call = NativeCall::new(wake, move || io.access.generate());
        commands.entity(entity).insert(GenerateTask(call));
    }
}

fn submit_store(
    authority: KeyAuthority,
    jobs: Populated<(Entity, &KeyIo, Option<&StoreBuffer>), With<StoreReady>>,
    mut commands: Commands,
) {
    for (entity, io, buffer) in &jobs {
        commands.entity(entity).remove::<StoreReady>();
        if !authority.io_accepted_write(io, entity) {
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
        let call = NativeCall::new(wake, move || io.access.write(&io.vault_id, &key));
        commands.entity(entity).insert(StoreTask(call));
    }
}

fn drain_read(mut jobs: Populated<(Entity, &mut ReadTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut jobs {
        let Some(result) = super::NativeCallPoll(&mut task.0).poll() else {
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
        let Some(result) = super::NativeCallPoll(&mut task.0).poll() else {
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
        let Some(result) = super::NativeCallPoll(&mut task.0).poll() else {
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
    authority: KeyAuthority,
    mut jobs: Populated<(Entity, &KeyIo, Option<&StoreBuffer>, &mut StoreTask)>,
    mut commands: Commands,
) {
    for (entity, io, buffer, mut task) in &mut jobs {
        let Some(result) = super::NativeCallPoll(&mut task.0).poll() else {
            continue;
        };
        commands.entity(entity).remove::<(StoreTask, StoreBuffer)>();
        let result = match result {
            Ok(receipt) => {
                if receipt.created && !authority.io_current(io) {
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
    authority: KeyAuthority,
    jobs: Populated<(Entity, &KeyIo, &PendingKeyOutcome)>,
    owners: Query<Option<&KeyLoading>, With<VaultKey>>,
    waiting: Query<(Entity, &KeyWaiting)>,
    pending: Query<
        (),
        (
            With<KeyRequester>,
            Without<KeyWaiting>,
            Without<PendingKeyOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    let has_pending = !pending.is_empty();
    for (job, io, result) in &jobs {
        let active = authority.io_accepted(io, job);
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
            .flatten()
            .is_some_and(|loading| loading.0 == job)
        {
            commands.entity(io.owner).remove::<KeyLoading>();
        }
        for (entity, link) in &waiting {
            if link.0 != job {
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
    authority: KeyAuthority,
    finished: Populated<
        (
            Entity,
            &PendingKeyOutcome,
            Option<&EntityTarget<VaultKey>>,
            Option<&KeyReply>,
            Has<EcsKeyCall>,
        ),
        (Without<KeyIo>, Without<KeyOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, result, target, key_reply, ecs_request) in &finished {
        let valid = authority.request_valid(entity);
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
            let owner = target.map(|t| vmux_ecs::EntityTargetOps(*t).entity());
            let generation =
                owner.and_then(|o| authority.owners.get(o).ok().map(|(_, g, _)| g.value));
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
