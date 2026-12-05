use bevy_ecs::component::StorageType;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use vmux_api::inspect::{ComponentValueRow, EntityDetail, RelationshipLink, ResourceDetail};

use crate::graph;
use crate::redaction::RedactionRegistry;
use crate::reflect;

pub fn read_entity(
    world: &World,
    entity: Entity,
    redaction: &RedactionRegistry,
) -> Option<EntityDetail> {
    let entity_ref = world.get_entity(entity).ok()?;
    let registry = world.get_resource::<AppTypeRegistry>().cloned();
    let guard = registry.as_ref().map(|reg| reg.read());
    let name = entity_ref
        .get::<Name>()
        .map(|name| name.as_str().to_string())
        .unwrap_or_else(|| format!("Entity({})", entity.index()));

    let mut components = Vec::new();
    let mut source_file = None;

    for &comp_id in entity_ref.archetype().components() {
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let full_name = info.name().to_string();
        let short = short_type_name(&full_name);
        let storage = match info.storage_type() {
            StorageType::Table => "Table",
            StorageType::SparseSet => "SparseSet",
        }
        .to_string();
        let size_bytes = info.layout().size() as u64;
        let (added_tick, changed_tick) = entity_ref
            .get_change_ticks_by_id(comp_id)
            .map(|ticks| (ticks.added.get(), ticks.changed.get()))
            .unwrap_or((0, 0));

        if source_file.is_none() {
            source_file = graph::source_for_type_name(&full_name);
        }

        let (reflected, redacted, value_json) =
            extract_component_value(entity_ref, info, guard.as_deref(), redaction);

        components.push(ComponentValueRow {
            id: comp_id.index() as u64,
            name: full_name,
            short_name: short,
            storage,
            size_bytes,
            reflected,
            redacted,
            added_tick,
            changed_tick,
            value_json,
        });
    }

    components.sort_by(|left, right| left.short_name.cmp(&right.short_name));
    let relationships = read_relationships(world, entity_ref);

    Some(EntityDetail {
        entity: entity.to_bits(),
        name,
        components,
        relationships,
        source_file,
    })
}

pub fn read_resource(
    world: &World,
    resource_name: &str,
    redaction: &RedactionRegistry,
) -> Option<ResourceDetail> {
    let registry = world.get_resource::<AppTypeRegistry>().cloned();
    let guard = registry.as_ref().map(|reg| reg.read());
    for (comp_id, entity) in world.resource_entities().iter() {
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let full_name = info.name().to_string();
        let short = short_type_name(&full_name);
        if full_name != resource_name && short != resource_name {
            continue;
        }
        let Ok(entity_ref) = world.get_entity(entity) else {
            continue;
        };
        let (reflected, redacted, value_json) =
            extract_component_value(entity_ref, info, guard.as_deref(), redaction);
        return Some(ResourceDetail {
            id: comp_id.index() as u64,
            source_file: graph::source_for_type_name(&full_name),
            name: full_name,
            short_name: short,
            reflected,
            redacted,
            size_bytes: info.layout().size() as u64,
            value_json,
        });
    }
    None
}

fn extract_component_value(
    entity_ref: EntityRef<'_>,
    info: &bevy_ecs::component::ComponentInfo,
    registry: Option<&bevy_reflect::TypeRegistry>,
    redaction: &RedactionRegistry,
) -> (bool, bool, String) {
    let full_name = info.name().to_string();
    if redaction.is_type_redacted(info.type_id(), &full_name) {
        return (
            false,
            true,
            RedactionRegistry::redacted_type_placeholder(&full_name),
        );
    }
    let Some(type_id) = info.type_id() else {
        return (false, false, String::new());
    };
    let Some(registry) = registry else {
        return (false, false, String::new());
    };
    let Some(registration) = registry.get(type_id) else {
        return (false, false, String::new());
    };
    let Some(reflect_component) = registration.data::<ReflectComponent>() else {
        return (false, false, String::new());
    };
    let Some(reflected) = reflect_component.reflect(entity_ref) else {
        return (false, false, String::new());
    };
    let (json, had_redaction) = reflect::to_json_string(reflected.as_partial_reflect(), redaction);
    (true, had_redaction, json)
}

fn read_relationships(world: &World, entity_ref: EntityRef<'_>) -> Vec<RelationshipLink> {
    let mut links = Vec::new();
    if let Some(parent) = entity_ref.get::<ChildOf>() {
        let target = parent.parent();
        let target_name = entity_label(world, target);
        links.push(RelationshipLink {
            relation: "ChildOf".to_string(),
            target: target.to_bits(),
            target_name,
        });
    }
    if let Some(children) = entity_ref.get::<Children>() {
        for target in children.iter().take(64) {
            links.push(RelationshipLink {
                relation: "Children".to_string(),
                target: target.to_bits(),
                target_name: entity_label(world, target),
            });
        }
    }
    links
}

fn entity_label(world: &World, entity: Entity) -> String {
    world
        .get::<Name>(entity)
        .map(|name| name.as_str().to_string())
        .unwrap_or_else(|| format!("Entity({})", entity.index()))
}

pub fn short_type_name(full: &str) -> String {
    let mut output = String::with_capacity(full.len());
    let mut token = String::new();
    for ch in full.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == ':' {
            token.push(ch);
        } else {
            if !token.is_empty() {
                output.push_str(token.rsplit("::").next().unwrap_or(&token));
                token.clear();
            }
            output.push(ch);
        }
    }
    if !token.is_empty() {
        output.push_str(token.rsplit("::").next().unwrap_or(&token));
    }
    output
}
