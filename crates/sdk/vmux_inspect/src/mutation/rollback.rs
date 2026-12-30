use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::serde::TypedReflectDeserializer;
use serde::de::DeserializeSeed;

use crate::mutate_value::{MutationPolicy, MutationRollbackEntry, RollbackMutationRequest};
use crate::trace::TraceAuditRequest;

pub(super) struct RollbackMutationCommand(pub(super) RollbackMutationRequest);

impl Command for RollbackMutationCommand {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let req = &self.0;
        let policy = world
            .query::<&MutationPolicy>()
            .iter(world)
            .next()
            .copied()
            .unwrap_or_default();
        let rejection = if !cfg!(debug_assertions) || !policy.build_enabled {
            Some("ECS mutation rollback is disabled in release builds".to_string())
        } else if !policy.session_unlocked {
            Some("Unlock dev mutation for this session before rolling back components".to_string())
        } else {
            None
        };
        if let Some(error) = rejection {
            world.write_message(TraceAuditRequest::from((
                "RollbackMutationRequest",
                None,
                req.actor,
                format!("rejected rollback {}: {error}", req.mutation_id),
            )));
            return Err(error);
        }
        let rollback_entry = {
            let mut query = world.query::<(Entity, &MutationRollbackEntry)>();
            query
                .iter(world)
                .find(|(_, entry)| entry.record.mutation_id == req.mutation_id)
                .map(|(entity, entry)| (entity, entry.clone()))
        };
        let Some((entry_entity, entry)) = rollback_entry else {
            let error = format!("mutation not found: {}", req.mutation_id);
            world.write_message(TraceAuditRequest::from((
                "RollbackMutationRequest",
                None,
                req.actor,
                format!("rejected rollback: {error}"),
            )));
            return Err(error);
        };
        if entry.record.rolled_back {
            let error = format!("mutation {} was already rolled back", req.mutation_id);
            world.write_message(TraceAuditRequest::from((
                entry.record.component_name.as_str(),
                Some(entry.record.entity),
                req.actor,
                format!("rejected rollback: {error}"),
            )));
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
        world.write_message(TraceAuditRequest::from((
            entry.record.component_name.as_str(),
            Some(entry.record.entity),
            req.actor,
            format!("rolled back mutation {}", req.mutation_id),
        )));
        Ok(())
    }
}
