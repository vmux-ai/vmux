use std::any::TypeId;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::serde::{TypedReflectDeserializer, TypedReflectSerializer};
use serde::de::DeserializeSeed;
use serde_json::Value;
use vmux_api::inspect::MutationRecord;

use crate::InspectProbeUpdateSet;
use crate::detail::TypeName;
use crate::mutate_value::{
    AppliedFieldMutation, FieldPathTarget, InspectMutateComponentRequest,
    InspectMutateComponentResponse, InspectMutationUnlockRequest, InspectMutationUnlockResponse,
    InspectRollbackMutationRequest, InspectRollbackMutationResponse, MutationAudit, MutationPolicy,
    MutationRollbackEntry, RecordMutationCommand,
};
use crate::redaction::{RedactedType, RedactionRegistry};
use crate::reflect::ReflectedJson;
use crate::snapshot::{InspectSnapshotCaptureRequest, InspectSnapshotCaptured, SnapshotApplySet};

pub(crate) struct MutationProbePlugin;

impl Plugin for MutationProbePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MutationPolicy>()
            .init_resource::<StagedMutationSeq>()
            .init_resource::<SnapshotCursor>()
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

#[derive(Resource, Default)]
struct StagedMutationSeq {
    next_snapshot_corr: u64,
}

#[derive(Resource, Default)]
struct SnapshotCursor(bevy_ecs::message::MessageCursor<InspectSnapshotCaptured>);

#[derive(Component)]
struct StagedMutation {
    snapshot_corr: u64,
    request: InspectMutateComponentRequest,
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
        MutationUnlockCommand(req).apply(world);
    }
    for req in mutations {
        StageMutateCommand(req).apply(world);
    }
    for req in rollbacks {
        let correlation_id = req.correlation_id;
        let mutation_id = req.mutation_id.clone();
        let result = RollbackMutationCommand(req).apply(world);
        world.write_message(InspectRollbackMutationResponse {
            correlation_id,
            mutation_id,
            result,
        });
    }
}

struct MutationUnlockCommand(InspectMutationUnlockRequest);

impl Command for MutationUnlockCommand {
    type Out = ();

    fn apply(self, world: &mut World) {
        let req = self.0;
        let policy = *world.resource::<MutationPolicy>();
        if req.unlocked && (!cfg!(debug_assertions) || !policy.build_enabled) {
            let error = "ECS mutation is disabled in release builds".to_string();
            world.write_message(MutationAudit::message(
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
        world.write_message(MutationAudit::message(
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
}

struct StageMutateCommand(InspectMutateComponentRequest);

impl Command for StageMutateCommand {
    type Out = ();

    fn apply(self, world: &mut World) {
        let req = self.0;
        let policy = *world.resource::<MutationPolicy>();
        let rejection = if !cfg!(debug_assertions) || !policy.build_enabled {
            Some("ECS mutation is disabled in release builds".to_string())
        } else if !policy.session_unlocked {
            Some("Unlock dev mutation for this session before editing components".to_string())
        } else {
            None
        };
        if let Some(error) = rejection {
            world.write_message(MutationAudit::message(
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
        if let Err(error) = crate::mutate_value::PrevalidateMutateCommand(req.clone()).apply(world)
        {
            world.write_message(MutationAudit::message(
                &req.component_name,
                Some(req.entity),
                req.actor,
                format!("rejected mutation: {error}"),
            ));
            world.write_message(InspectMutateComponentResponse {
                correlation_id: req.correlation_id,
                result: Err(error),
            });
            return;
        }
        let short_name = TypeName(&req.component_name).short();
        let snap_corr = {
            let mut seq = world.resource_mut::<StagedMutationSeq>();
            seq.next_snapshot_corr = seq.next_snapshot_corr.wrapping_add(1);
            0x6d75_7400_0000_0000 | seq.next_snapshot_corr
        };
        world.spawn((
            Name::new(format!("StagedMutation {snap_corr}")),
            StagedMutation {
                snapshot_corr: snap_corr,
                request: req,
            },
        ));
        world.write_message(InspectSnapshotCaptureRequest {
            correlation_id: snap_corr,
            label: Some(format!("Pre-mutate {short_name}")),
        });
    }
}

fn finalize_mutations(world: &mut World) {
    let staged_entities: Vec<(Entity, u64)> = {
        let mut query = world.query::<(Entity, &StagedMutation)>();
        query
            .iter(world)
            .map(|(entity, staged)| (entity, staged.snapshot_corr))
            .collect()
    };
    let captured: Vec<InspectSnapshotCaptured> =
        world.resource_scope::<SnapshotCursor, _>(|world, mut cursor| {
            let messages = world.resource::<bevy_ecs::message::Messages<InspectSnapshotCaptured>>();
            if staged_entities.is_empty() {
                cursor.0.clear(messages);
                return Vec::new();
            }
            cursor
                .0
                .read(messages)
                .filter(|item| {
                    staged_entities
                        .iter()
                        .any(|(_, corr)| *corr == item.correlation_id)
                })
                .cloned()
                .collect()
        });
    if captured.is_empty() {
        return;
    }
    for snap in captured {
        let Some((staged_entity, _)) = staged_entities
            .iter()
            .copied()
            .find(|(_, corr)| *corr == snap.correlation_id)
        else {
            continue;
        };
        let Some(staged) = world
            .get_entity_mut(staged_entity)
            .ok()
            .and_then(|mut entity_mut| entity_mut.take::<StagedMutation>())
        else {
            continue;
        };
        world.despawn(staged_entity);
        let req = staged.request;
        let result = match snap.result {
            Ok(summary) => ApplyReflectedMutation {
                req: req.clone(),
                snapshot_id: summary.id,
            }
            .apply(world),
            Err(error) => Err(format!("pre-mutation snapshot failed: {error}")),
        };
        match &result {
            Ok(record) => {
                world.write_message(MutationAudit::message(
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
                world.write_message(MutationAudit::message(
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

struct ApplyReflectedMutation {
    req: InspectMutateComponentRequest,
    snapshot_id: String,
}

impl Command for ApplyReflectedMutation {
    type Out = Result<MutationRecord, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self { req, snapshot_id } = self;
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
        let resolve = ResolveComponentCommand {
            entity,
            requested: req.component_name.clone(),
        };
        let (type_id, full_name, short_name) = resolve.apply(world)?;
        if bool::from(RedactedType {
            registry: &redaction,
            type_id: Some(type_id),
            type_name: &full_name,
        }) {
            return Err(format!(
                "refusing to mutate redacted component {short_name}"
            ));
        }
        let (before_json, after_json, previous_reflect_json) = {
            let guard = registry.read();
            let reflect_comp = guard
                .get(type_id)
                .and_then(|reg| reg.data::<ReflectComponent>())
                .ok_or_else(|| format!("component {short_name} is not reflected"))?;
            let mut entity_mut = world
                .get_entity_mut(entity)
                .map_err(|_| format!("entity {} no longer exists", req.entity))?;
            let (before_json, previous_value, previous_reflect_json) = {
                let reflected =
                    reflect_comp
                        .reflect(entity_mut.as_readonly())
                        .ok_or_else(|| {
                            format!("entity {} does not contain {short_name}", req.entity)
                        })?;
                let before = ReflectedJson::from((&redaction, reflected.as_partial_reflect()));
                if before.redacted {
                    return Err(format!(
                        "refusing to mutate component {short_name} containing redacted fields"
                    ));
                }
                let previous = reflected.to_dynamic().map_err(|error| {
                    format!("failed to snapshot previous value for {short_name}: {error}")
                })?;
                let ser = TypedReflectSerializer::new(reflected.as_partial_reflect(), &guard);
                let reflect_json = serde_json::to_string(&ser).map_err(|error| {
                    format!("failed to serialize rollback snapshot for {short_name}: {error}")
                })?;
                (before.text, previous, reflect_json)
            };
            let outcome = {
                let mut reflected = reflect_comp.reflect_mut(&mut entity_mut).ok_or_else(|| {
                    format!("entity {} does not contain {short_name}", req.entity)
                })?;
                let target = FieldPathTarget::try_from((
                    &redaction,
                    reflected.as_partial_reflect_mut(),
                    req.field_path.as_str(),
                ))?
                .0;
                AppliedFieldMutation::try_from((&redaction, target, &parsed))
                    .map(|_| ReflectedJson::from((&redaction, reflected.as_partial_reflect())).text)
            };
            match outcome {
                Ok(after) => (before_json, after, previous_reflect_json),
                Err(error) => {
                    reflect_comp.apply(&mut entity_mut, previous_value.as_ref());
                    return Err(error);
                }
            }
        };
        Ok(RecordMutationCommand {
            entity: req.entity,
            type_id,
            component_name: full_name,
            short_name,
            before_json,
            after_json,
            actor: req.actor,
            snapshot_id,
            previous_reflect_json,
        }
        .apply(world)
        .unwrap())
    }
}

struct RollbackMutationCommand(InspectRollbackMutationRequest);

impl Command for RollbackMutationCommand {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let req = &self.0;
        let policy = *world.resource::<MutationPolicy>();
        let rejection = if !cfg!(debug_assertions) || !policy.build_enabled {
            Some("ECS mutation rollback is disabled in release builds".to_string())
        } else if !policy.session_unlocked {
            Some("Unlock dev mutation for this session before rolling back components".to_string())
        } else {
            None
        };
        if let Some(error) = rejection {
            world.write_message(MutationAudit::message(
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
            world.write_message(MutationAudit::message(
                "InspectRollbackMutationRequest",
                None,
                req.actor,
                format!("rejected rollback: {error}"),
            ));
            return Err(error);
        };
        let entry = world
            .get::<MutationRollbackEntry>(entry_entity)
            .unwrap()
            .clone();
        if entry.record.rolled_back {
            let error = format!("mutation {} was already rolled back", req.mutation_id);
            world.write_message(MutationAudit::message(
                &entry.record.component_name,
                Some(entry.record.entity),
                req.actor,
                format!("rejected rollback: {error}"),
            ));
            return Err(error);
        }
        let registry = world
            .get_resource::<AppTypeRegistry>()
            .cloned()
            .ok_or_else(|| "AppTypeRegistry is unavailable".to_string())?;
        let target_entity = Entity::try_from_bits(entry.record.entity)
            .ok_or_else(|| format!("invalid target entity: {}", entry.record.entity))?;
        {
            let guard = registry.read();
            let registration = guard.get(entry.component_type_id).ok_or_else(|| {
                format!(
                    "component {} is no longer registered",
                    entry.record.component_name
                )
            })?;
            let reflect_comp = registration.data::<ReflectComponent>().ok_or_else(|| {
                format!(
                    "component {} is no longer reflected",
                    entry.record.component_name
                )
            })?;
            let mut deserializer = serde_json::Deserializer::from_str(&entry.previous_reflect_json);
            let restored = TypedReflectDeserializer::new(registration, &guard)
                .deserialize(&mut deserializer)
                .map_err(|error| format!("corrupt pre-mutation snapshot: {error}"))?;
            let mut entity_mut = world
                .get_entity_mut(target_entity)
                .map_err(|_| format!("entity {} no longer exists", entry.record.entity))?;
            if reflect_comp.reflect(entity_mut.as_readonly()).is_none() {
                return Err(format!(
                    "entity {} no longer contains {}",
                    entry.record.entity, entry.record.short_name
                ));
            }
            reflect_comp.apply(&mut entity_mut, restored.as_ref());
        }
        if let Some(mut stored) = world.get_mut::<MutationRollbackEntry>(entry_entity) {
            stored.record.rolled_back = true;
        }
        world.write_message(MutationAudit::message(
            &entry.record.component_name,
            Some(entry.record.entity),
            req.actor,
            format!("rolled back mutation {}", req.mutation_id),
        ));
        Ok(())
    }
}

pub(crate) struct ResolveComponentCommand {
    pub(crate) entity: Entity,
    pub(crate) requested: String,
}

impl Command for ResolveComponentCommand {
    type Out = Result<(TypeId, String, String), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let entity_ref = world
            .get_entity(self.entity)
            .map_err(|_| format!("entity {} not found", self.entity.to_bits()))?;
        for &comp_id in entity_ref.archetype().components() {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let short = TypeName(&full_name).short();
            if full_name == self.requested || short == self.requested {
                let type_id = info
                    .type_id()
                    .ok_or_else(|| format!("component {short} has no Rust TypeId"))?;
                return Ok((type_id, full_name, short));
            }
        }
        Err(format!("component not found on entity: {}", self.requested))
    }
}
