use std::any::TypeId;
use std::collections::HashMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::PartialReflect;
use serde_json::Value;
use uuid::Uuid as RawUuid;
use vmux_api::inspect::{MutationActor, MutationRecord};
use vmux_ecs::UnixMillis;

use crate::detail::short_type_name;
use crate::mutate_value::{apply_json_value, audit_message, navigate_field};
use crate::redaction::RedactionRegistry;
use crate::reflect;
use crate::snapshot::{InspectSnapshotCaptureRequest, InspectSnapshotCaptured, SnapshotApplySet};
use crate::{InspectProbeUpdateSet, RuntimeIdentity};

pub const INSPECT_MUTATE_PERMISSION: &str = "inspect.mutate";

pub const fn mutation_build_enabled() -> bool {
    cfg!(debug_assertions)
}

pub(crate) struct MutationProbePlugin;

impl Plugin for MutationProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MutationPolicy>()
            .init_resource::<StagedMutations>()
            .add_message::<InspectMutationUnlockRequest>()
            .add_message::<InspectMutationUnlockResponse>()
            .add_message::<InspectMutateComponentRequest>()
            .add_message::<InspectMutateComponentResponse>()
            .add_message::<InspectRollbackMutationRequest>()
            .add_message::<InspectRollbackMutationResponse>()
            .add_systems(
                Update,
                stage_requests
                    .before(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
            )
            .add_systems(
                Update,
                finalize_mutations
                    .after(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
            );
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationPolicy {
    pub build_enabled: bool,
    pub session_unlocked: bool,
}

impl Default for MutationPolicy {
    fn default() -> Self {
        Self {
            build_enabled: mutation_build_enabled(),
            session_unlocked: false,
        }
    }
}

#[derive(Resource, Default)]
struct StagedMutations {
    next_snapshot_corr: u64,
    pending: HashMap<u64, InspectMutateComponentRequest>,
}

#[derive(Component)]
pub struct MutationRollbackEntry {
    pub record: MutationRecord,
    pub component_type_id: TypeId,
    pub previous_value: Box<dyn PartialReflect>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutationUnlockRequest {
    pub correlation_id: u64,
    pub unlocked: bool,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutationUnlockResponse {
    pub correlation_id: u64,
    pub unlocked: bool,
    pub allowed: bool,
    pub error: Option<String>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutateComponentRequest {
    pub correlation_id: u64,
    pub entity: u64,
    pub component_name: String,
    pub field_path: String,
    pub new_value_json: String,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectMutateComponentResponse {
    pub correlation_id: u64,
    pub result: Result<MutationRecord, String>,
}

#[derive(Message, Clone, Debug)]
pub struct InspectRollbackMutationRequest {
    pub correlation_id: u64,
    pub mutation_id: String,
    pub actor: MutationActor,
}

#[derive(Message, Clone, Debug)]
pub struct InspectRollbackMutationResponse {
    pub correlation_id: u64,
    pub mutation_id: String,
    pub result: Result<(), String>,
}

fn stage_requests(world: &mut World) {
    let unlocks: Vec<InspectMutationUnlockRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectMutationUnlockRequest>>()
        .drain()
        .collect();
    let mutations: Vec<InspectMutateComponentRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectMutateComponentRequest>>()
        .drain()
        .collect();
    let rollbacks: Vec<InspectRollbackMutationRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectRollbackMutationRequest>>()
        .drain()
        .collect();

    for req in unlocks {
        handle_unlock(world, req);
    }
    for req in mutations {
        stage_mutate(world, req);
    }
    for req in rollbacks {
        let result = handle_rollback(world, &req);
        world.write_message(InspectRollbackMutationResponse {
            correlation_id: req.correlation_id,
            mutation_id: req.mutation_id,
            result,
        });
    }
}

fn handle_unlock(world: &mut World, req: InspectMutationUnlockRequest) {
    let policy = *world.resource::<MutationPolicy>();
    if req.unlocked && (!cfg!(debug_assertions) || !policy.build_enabled) {
        let error = "ECS mutation is disabled in release builds".to_string();
        world.write_message(audit_message(
            "InspectMutationUnlockRequest",
            None,
            req.actor,
            format!("rejected unlock: {error}"),
        ));
        world.write_message(InspectMutationUnlockResponse {
            correlation_id: req.correlation_id,
            unlocked: false,
            allowed: false,
            error: Some(error),
        });
        return;
    }
    world.resource_mut::<MutationPolicy>().session_unlocked = req.unlocked;
    let action = if req.unlocked { "unlocked" } else { "locked" };
    world.write_message(audit_message(
        "InspectMutationUnlockRequest",
        None,
        req.actor,
        format!("dev mutation session {action}"),
    ));
    world.write_message(InspectMutationUnlockResponse {
        correlation_id: req.correlation_id,
        unlocked: req.unlocked,
        allowed: policy.build_enabled && cfg!(debug_assertions),
        error: None,
    });
}

fn stage_mutate(world: &mut World, req: InspectMutateComponentRequest) {
    let policy = *world.resource::<MutationPolicy>();
    let rejection = if !cfg!(debug_assertions) || !policy.build_enabled {
        Some("ECS mutation is disabled in release builds".to_string())
    } else if !policy.session_unlocked {
        Some("Unlock dev mutation for this session before editing components".to_string())
    } else {
        None
    };
    if let Some(error) = rejection {
        world.write_message(audit_message(
            &req.component_name,
            Some(req.entity),
            req.actor,
            format!("rejected: {error}"),
        ));
        world.write_message(InspectMutateComponentResponse {
            correlation_id: req.correlation_id,
            result: Err(error),
        });
        return;
    }
    let short_name = short_type_name(&req.component_name);
    let snap_corr = {
        let mut staged = world.resource_mut::<StagedMutations>();
        staged.next_snapshot_corr = staged.next_snapshot_corr.wrapping_add(1);
        let id = 0x6d75_7400_0000_0000 | staged.next_snapshot_corr;
        staged.pending.insert(id, req);
        id
    };
    world.write_message(InspectSnapshotCaptureRequest {
        correlation_id: snap_corr,
        label: Some(format!("Pre-mutate {short_name}")),
    });
}

fn finalize_mutations(world: &mut World) {
    if world.resource::<StagedMutations>().pending.is_empty() {
        return;
    }
    let pending_keys: Vec<u64> = world
        .resource::<StagedMutations>()
        .pending
        .keys()
        .copied()
        .collect();
    let captured: Vec<InspectSnapshotCaptured> = {
        let mut messages =
            world.resource_mut::<bevy_ecs::message::Messages<InspectSnapshotCaptured>>();
        let mut ours = Vec::new();
        let mut others = Vec::new();
        for item in messages.drain() {
            if pending_keys.contains(&item.correlation_id) {
                ours.push(item);
            } else {
                others.push(item);
            }
        }
        for item in others {
            messages.write(item);
        }
        ours
    };
    for snap in captured {
        let Some(req) = world
            .resource_mut::<StagedMutations>()
            .pending
            .remove(&snap.correlation_id)
        else {
            continue;
        };
        let result = match snap.result {
            Ok(summary) => apply_reflected_mutation(world, &req, summary.id),
            Err(error) => Err(format!("pre-mutation snapshot failed: {error}")),
        };
        match &result {
            Ok(record) => {
                world.write_message(audit_message(
                    &record.component_name,
                    Some(record.entity),
                    record.actor,
                    format!(
                        "applied mutation {} (snapshot {}) on {}",
                        record.mutation_id, record.snapshot_id, record.short_name
                    ),
                ));
            }
            Err(error) => {
                world.write_message(audit_message(
                    &req.component_name,
                    Some(req.entity),
                    req.actor,
                    format!("rejected mutation: {error}"),
                ));
            }
        }
        world.write_message(InspectMutateComponentResponse {
            correlation_id: req.correlation_id,
            result,
        });
    }
}

fn apply_reflected_mutation(
    world: &mut World,
    req: &InspectMutateComponentRequest,
    snapshot_id: String,
) -> Result<MutationRecord, String> {
    let parsed: Value = serde_json::from_str(&req.new_value_json)
        .map_err(|error| format!("invalid JSON payload: {error}"))?;
    let entity = Entity::try_from_bits(req.entity)
        .ok_or_else(|| format!("invalid entity bits: {}", req.entity))?;
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let registry = world
        .get_resource::<AppTypeRegistry>()
        .cloned()
        .ok_or_else(|| "AppTypeRegistry is unavailable".to_string())?;
    let (type_id, full_name, short_name) = resolve_component(world, entity, &req.component_name)?;
    if redaction.is_type_redacted(Some(type_id), &full_name) {
        return Err(format!(
            "refusing to mutate redacted component {short_name}"
        ));
    }

    let (before_json, previous_value) = {
        let guard = registry.read();
        let reflect_comp = guard
            .get(type_id)
            .and_then(|reg| reg.data::<ReflectComponent>())
            .ok_or_else(|| format!("component {short_name} is not reflected"))?;
        let entity_ref = world
            .get_entity(entity)
            .map_err(|_| format!("entity {} no longer exists", req.entity))?;
        let reflected = reflect_comp
            .reflect(entity_ref)
            .ok_or_else(|| format!("entity {} does not contain {short_name}", req.entity))?;
        let (before_json, had_redaction) =
            reflect::to_json_string(reflected.as_partial_reflect(), &redaction);
        if had_redaction {
            return Err(format!(
                "refusing to mutate component {short_name} containing redacted fields"
            ));
        }
        let previous = reflected.to_dynamic().map_err(|error| {
            format!("failed to snapshot previous value for {short_name}: {error}")
        })?;
        (before_json, previous)
    };

    let after_json = {
        let guard = registry.read();
        let reflect_comp = guard
            .get(type_id)
            .and_then(|reg| reg.data::<ReflectComponent>())
            .ok_or_else(|| format!("component {short_name} is not reflected"))?;
        let mut entity_mut = world
            .get_entity_mut(entity)
            .map_err(|_| format!("entity {} no longer exists", req.entity))?;
        let outcome = {
            let mut reflected = reflect_comp
                .reflect_mut(&mut entity_mut)
                .ok_or_else(|| format!("entity {} does not contain {short_name}", req.entity))?;
            let target = navigate_field(
                reflected.as_partial_reflect_mut(),
                &req.field_path,
                &redaction,
            )?;
            apply_json_value(target, &parsed, &redaction)
                .map(|()| reflect::to_json_string(reflected.as_partial_reflect(), &redaction).0)
        };
        match outcome {
            Ok(after) => after,
            Err(error) => {
                reflect_comp.apply(&mut entity_mut, previous_value.as_ref());
                return Err(error);
            }
        }
    };

    let runtime_id = {
        let mut query = world.query::<&RuntimeIdentity>();
        query
            .iter(world)
            .next()
            .map(|rt| rt.id.clone())
            .unwrap_or_else(|| "local".to_string())
    };
    let mutation_id = format!("mut-{}", &RawUuid::new_v4().simple().to_string()[..8]);
    let record = MutationRecord {
        mutation_id: mutation_id.clone(),
        runtime_id,
        entity: req.entity,
        component_name: full_name,
        short_name,
        before_json,
        after_json,
        actor: req.actor,
        snapshot_id,
        rolled_back: false,
        applied_at_ms: UnixMillis::now().0,
    };
    world.spawn((
        Name::new(format!("Mutation {mutation_id}")),
        MutationRollbackEntry {
            record: record.clone(),
            component_type_id: type_id,
            previous_value,
        },
    ));
    Ok(record)
}

fn handle_rollback(world: &mut World, req: &InspectRollbackMutationRequest) -> Result<(), String> {
    let policy = *world.resource::<MutationPolicy>();
    if !cfg!(debug_assertions) || !policy.build_enabled {
        let error = "ECS mutation rollback is disabled in release builds".to_string();
        world.write_message(audit_message(
            "InspectRollbackMutationRequest",
            None,
            req.actor,
            format!("rejected rollback {}: {error}", req.mutation_id),
        ));
        return Err(error);
    }
    let rollback_entity = {
        let mut query = world.query::<(Entity, &MutationRollbackEntry)>();
        query
            .iter(world)
            .find(|(_, entry)| entry.record.mutation_id == req.mutation_id)
            .map(|(entity, _)| entity)
    };
    let Some(entry_entity) = rollback_entity else {
        let error = format!("mutation not found: {}", req.mutation_id);
        world.write_message(audit_message(
            "InspectRollbackMutationRequest",
            None,
            req.actor,
            format!("rejected rollback: {error}"),
        ));
        return Err(error);
    };
    let (target_bits, type_id, component_name, already_rolled_back, previous) = {
        let entry = world.get::<MutationRollbackEntry>(entry_entity).unwrap();
        let previous = entry
            .previous_value
            .to_dynamic()
            .map_err(|error| format!("failed to clone rollback snapshot: {error}"))?;
        (
            entry.record.entity,
            entry.component_type_id,
            entry.record.component_name.clone(),
            entry.record.rolled_back,
            previous,
        )
    };
    if already_rolled_back {
        let error = format!("mutation {} was already rolled back", req.mutation_id);
        world.write_message(audit_message(
            &component_name,
            Some(target_bits),
            req.actor,
            format!("rejected rollback: {error}"),
        ));
        return Err(error);
    }
    let registry = world
        .get_resource::<AppTypeRegistry>()
        .cloned()
        .ok_or_else(|| "AppTypeRegistry is unavailable".to_string())?;
    let target_entity = Entity::try_from_bits(target_bits)
        .ok_or_else(|| format!("invalid target entity: {target_bits}"))?;
    {
        let guard = registry.read();
        let reflect_comp = guard
            .get(type_id)
            .and_then(|reg| reg.data::<ReflectComponent>())
            .ok_or_else(|| format!("component {component_name} is no longer reflected"))?;
        let mut entity_mut = world
            .get_entity_mut(target_entity)
            .map_err(|_| format!("entity {target_bits} no longer exists"))?;
        reflect_comp.apply(&mut entity_mut, previous.as_ref());
    }
    if let Some(mut entry) = world.get_mut::<MutationRollbackEntry>(entry_entity) {
        entry.record.rolled_back = true;
    }
    world.write_message(audit_message(
        &component_name,
        Some(target_bits),
        req.actor,
        format!("rolled back mutation {}", req.mutation_id),
    ));
    Ok(())
}

fn resolve_component(
    world: &World,
    entity: Entity,
    requested: &str,
) -> Result<(TypeId, String, String), String> {
    let entity_ref = world
        .get_entity(entity)
        .map_err(|_| format!("entity {} not found", entity.to_bits()))?;
    for &comp_id in entity_ref.archetype().components() {
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let full_name = info.name().to_string();
        let short = short_type_name(&full_name);
        if full_name == requested || short == requested {
            let type_id = info
                .type_id()
                .ok_or_else(|| format!("component {short} has no Rust TypeId"))?;
            return Ok((type_id, full_name, short));
        }
    }
    Err(format!("component not found on entity: {requested}"))
}
