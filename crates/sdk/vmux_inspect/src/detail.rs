use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::component::StorageType;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use vmux_api::inspect::{ComponentValueRow, EntityDetail, RelationshipLink, ResourceDetail};

use crate::graph;
use crate::redaction::RedactionRegistry;
use crate::reflect;
use crate::{
    InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription, InspectWatchers,
};

pub(crate) struct DetailProbePlugin;

impl Plugin for DetailProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InspectEntityRequest>()
            .add_message::<InspectEntityResponse>()
            .add_message::<InspectResourceRequest>()
            .add_message::<InspectResourceResponse>()
            .add_systems(Update, collect.in_set(InspectProbeUpdateSet))
            .add_systems(Last, collect.in_set(InspectProbeSet::Collect));
    }
}

#[derive(Message, Clone)]
pub struct InspectEntityRequest {
    pub correlation_id: u64,
    pub entity: u64,
}

#[derive(Message, Clone)]
pub struct InspectEntityResponse {
    pub correlation_id: u64,
    pub detail: Option<EntityDetail>,
}

#[derive(Message, Clone)]
pub struct InspectResourceRequest {
    pub correlation_id: u64,
    pub name: String,
}

#[derive(Message, Clone)]
pub struct InspectResourceResponse {
    pub correlation_id: u64,
    pub detail: Option<ResourceDetail>,
}

fn collect(world: &mut World) {
    let entity_reqs: Vec<InspectEntityRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectEntityRequest>>()
        .drain()
        .collect();
    let res_reqs: Vec<InspectResourceRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectResourceRequest>>()
        .drain()
        .collect();
    let active_watchers = world
        .get_resource::<InspectWatchers>()
        .is_some_and(InspectWatchers::is_active);
    let dirty_subs: Vec<(Entity, Option<u64>, Option<String>)> = if active_watchers {
        let mut query = world.query::<(Entity, &InspectSubscription)>();
        query
            .iter(world)
            .filter(|(_, sub)| sub.dirty)
            .map(|(entity, sub)| (entity, sub.selected_entity, sub.selected_resource.clone()))
            .collect()
    } else {
        Vec::new()
    };

    if entity_reqs.is_empty() && res_reqs.is_empty() && dirty_subs.is_empty() {
        return;
    }

    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();

    let mut entity_targets: Vec<(Option<u64>, Option<Entity>, u64)> = Vec::new();
    for req in entity_reqs {
        entity_targets.push((Some(req.correlation_id), None, req.entity));
    }
    for (page, selected_entity, _) in &dirty_subs {
        if let Some(bits) = selected_entity {
            entity_targets.push((None, Some(*page), *bits));
        } else if let Some(mut proj) = world.get_mut::<InspectProjection>(*page) {
            proj.entity_detail = None;
        }
    }
    for (corr, page, bits) in entity_targets {
        let detail =
            Entity::try_from_bits(bits).and_then(|entity| read_entity(world, entity, &redaction));
        if let Some(correlation_id) = corr {
            world.write_message(InspectEntityResponse {
                correlation_id,
                detail,
            });
        } else if let Some(page) = page
            && let Some(mut proj) = world.get_mut::<InspectProjection>(page)
        {
            proj.entity_detail = detail;
        }
    }

    let mut resource_targets: Vec<(Option<u64>, Option<Entity>, String)> = Vec::new();
    for req in res_reqs {
        resource_targets.push((Some(req.correlation_id), None, req.name));
    }
    for (page, _, selected_resource) in &dirty_subs {
        if let Some(name) = selected_resource {
            resource_targets.push((None, Some(*page), name.clone()));
        } else if let Some(mut proj) = world.get_mut::<InspectProjection>(*page) {
            proj.resource_detail = None;
        }
    }
    for (corr, page, name) in resource_targets {
        let detail = read_resource(world, &name, &redaction);
        if let Some(correlation_id) = corr {
            world.write_message(InspectResourceResponse {
                correlation_id,
                detail,
            });
        } else if let Some(page) = page
            && let Some(mut proj) = world.get_mut::<InspectProjection>(page)
        {
            proj.resource_detail = detail;
        }
    }
}

fn read_entity(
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
            extract_entity_value(entity_ref, info, guard.as_deref(), redaction);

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

fn read_resource(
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
            extract_resource_value(entity_ref, info, guard.as_deref(), redaction);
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

fn extract_entity_value(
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
    let Some(reflect_component) = info
        .type_id()
        .and_then(|id| registry?.get(id))
        .and_then(|reg| reg.data::<ReflectComponent>())
    else {
        return (false, false, String::new());
    };
    let Some(reflected) = reflect_component.reflect(entity_ref) else {
        return (false, false, String::new());
    };
    let (json, had_redaction) =
        reflect::ReflectEncoder::new(redaction).to_json_string(reflected.as_partial_reflect());
    (true, had_redaction, json)
}

fn extract_resource_value(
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
    let Some(reflect_component) = info
        .type_id()
        .and_then(|id| registry?.get(id))
        .and_then(|reg| reg.data::<ReflectComponent>())
    else {
        return (false, false, String::new());
    };
    let Some(reflected) = reflect_component.reflect(entity_ref) else {
        return (false, false, String::new());
    };
    let (json, had_redaction) =
        reflect::ReflectEncoder::new(redaction).to_json_string(reflected.as_partial_reflect());
    (true, had_redaction, json)
}

fn read_relationships(world: &World, entity_ref: EntityRef<'_>) -> Vec<RelationshipLink> {
    let mut links = Vec::new();
    if let Some(parent) = entity_ref.get::<ChildOf>() {
        let target = parent.parent();
        let target_name = world
            .get::<Name>(target)
            .map(|name| name.as_str().to_string())
            .unwrap_or_else(|| format!("Entity({})", target.index()));
        links.push(RelationshipLink {
            relation: "ChildOf".to_string(),
            target: target.to_bits(),
            target_name,
        });
    }
    if let Some(children) = entity_ref.get::<Children>() {
        for target in children.iter().take(64) {
            let target_name = world
                .get::<Name>(target)
                .map(|name| name.as_str().to_string())
                .unwrap_or_else(|| format!("Entity({})", target.index()));
            links.push(RelationshipLink {
                relation: "Children".to_string(),
                target: target.to_bits(),
                target_name,
            });
        }
    }
    links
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
