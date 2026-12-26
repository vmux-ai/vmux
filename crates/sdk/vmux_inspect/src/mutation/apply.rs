use std::any::TypeId;

use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::serde::TypedReflectSerializer;
use serde_json::Value;
use vmux_api::inspect::MutationRecord;

use crate::detail::TypeName;
use crate::mutate_value::{
    AppliedFieldMutation, FieldPathTarget, InspectMutateComponentRequest, RecordMutationCommand,
};
use crate::redaction::{RedactedType, RedactionConfig};
use crate::reflect::ReflectedJson;

pub(super) struct ApplyReflectedMutation {
    pub(super) req: InspectMutateComponentRequest,
    pub(super) snapshot_id: String,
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
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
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
            config: &redaction,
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
        let Ok(record) = RecordMutationCommand {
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
        .apply(world);
        Ok(record)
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
