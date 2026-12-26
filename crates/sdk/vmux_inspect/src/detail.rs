use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::component::StorageType;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use vmux_api::inspect::{ComponentValueRow, EntityDetail, RelationshipLink, ResourceDetail};

use crate::graph::SourcePath;
use crate::redaction::{RedactedType, RedactedTypePlaceholder, RedactionConfig};
use crate::reflect::ReflectedJson;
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
            .add_systems(Update, collect_requests.in_set(InspectProbeUpdateSet))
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

fn collect_requests(world: &mut World) {
    EntityDetailProbe(false).apply(world);
    ResourceDetailProbe(false).apply(world);
}

fn collect(world: &mut World) {
    EntityDetailProbe(true).apply(world);
    ResourceDetailProbe(true).apply(world);
}

struct EntityDetailProbe(bool);

impl Command for EntityDetailProbe {
    type Out = ();

    fn apply(self, world: &mut World) {
        let entity_reqs: Vec<InspectEntityRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<InspectEntityRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .query::<&InspectWatchers>()
                .iter(world)
                .next()
                .is_some_and(|watchers| watchers.count > 0);
        let dirty_subs: Vec<(Entity, Option<u64>)> = if active_watchers {
            let mut query = world.query::<(Entity, &InspectSubscription)>();
            query
                .iter(world)
                .filter(|(_, sub)| sub.dirty)
                .map(|(entity, sub)| (entity, sub.selected_entity))
                .collect()
        } else {
            Vec::new()
        };
        if entity_reqs.is_empty() && dirty_subs.is_empty() {
            return;
        }
        let redaction = world
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
            .cloned()
            .unwrap_or_default();
        let mut entity_targets: Vec<(Option<u64>, Option<Entity>, u64)> = Vec::new();
        for req in entity_reqs {
            entity_targets.push((Some(req.correlation_id), None, req.entity));
        }
        for (page, selected_entity) in &dirty_subs {
            if let Some(bits) = selected_entity {
                entity_targets.push((None, Some(*page), *bits));
            } else if let Some(mut proj) = world.get_mut::<InspectProjection>(*page) {
                proj.entity_detail = None;
            }
        }
        for (corr, page, bits) in entity_targets {
            let detail = Entity::try_from_bits(bits).and_then(|entity| {
                let Ok(detail) = EntityDetailRead {
                    entity,
                    redaction: redaction.clone(),
                }
                .apply(world);
                detail
            });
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
    }
}

struct ResourceDetailProbe(bool);

impl Command for ResourceDetailProbe {
    type Out = ();

    fn apply(self, world: &mut World) {
        let res_reqs: Vec<InspectResourceRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<InspectResourceRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .query::<&InspectWatchers>()
                .iter(world)
                .next()
                .is_some_and(|watchers| watchers.count > 0);
        let dirty_subs: Vec<(Entity, Option<String>)> = if active_watchers {
            let mut query = world.query::<(Entity, &InspectSubscription)>();
            query
                .iter(world)
                .filter(|(_, sub)| sub.dirty)
                .map(|(entity, sub)| (entity, sub.selected_resource.clone()))
                .collect()
        } else {
            Vec::new()
        };
        if res_reqs.is_empty() && dirty_subs.is_empty() {
            return;
        }
        let redaction = world
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
            .cloned()
            .unwrap_or_default();
        let mut resource_targets: Vec<(Option<u64>, Option<Entity>, String)> = Vec::new();
        for req in res_reqs {
            resource_targets.push((Some(req.correlation_id), None, req.name));
        }
        for (page, selected_resource) in &dirty_subs {
            if let Some(name) = selected_resource {
                resource_targets.push((None, Some(*page), name.clone()));
            } else if let Some(mut proj) = world.get_mut::<InspectProjection>(*page) {
                proj.resource_detail = None;
            }
        }
        for (corr, page, name) in resource_targets {
            let Ok(detail) = ResourceDetailRead {
                resource_name: name,
                redaction: redaction.clone(),
            }
            .apply(world);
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
}

struct EntityDetailRead {
    entity: Entity,
    redaction: RedactionConfig,
}

impl Command for EntityDetailRead {
    type Out = Result<Option<EntityDetail>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self { entity, redaction } = self;
        let Ok(entity_ref) = world.get_entity(entity) else {
            return Ok(None);
        };
        let name = entity_ref
            .get::<Name>()
            .map(|name| name.as_str().to_string())
            .unwrap_or_else(|| format!("Entity({})", entity.index()));
        let comp_ids: Vec<bevy_ecs::component::ComponentId> =
            entity_ref.archetype().components().to_vec();

        let mut components = Vec::new();
        let mut source_file = None;

        for comp_id in comp_ids {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let short = TypeName(&full_name).short();
            let storage = match info.storage_type() {
                StorageType::Table => "Table",
                StorageType::SparseSet => "SparseSet",
            }
            .to_string();
            let size_bytes = info.layout().size() as u64;
            let (added_tick, changed_tick) = world
                .get_entity(entity)
                .ok()
                .and_then(|entity_ref| entity_ref.get_change_ticks_by_id(comp_id))
                .map(|ticks| (ticks.added.get(), ticks.changed.get()))
                .unwrap_or((0, 0));

            if source_file.is_none() {
                source_file = SourcePath(&full_name).from_type_name();
            }

            let Ok((reflected, redacted, value_json)) = ReflectedValueRead {
                entity,
                comp_id,
                redaction: redaction.clone(),
            }
            .apply(world);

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
        let Ok(relationships) = RelationshipsRead { entity }.apply(world);

        Ok(Some(EntityDetail {
            entity: entity.to_bits(),
            name,
            components,
            relationships,
            source_file,
        }))
    }
}

struct ResourceDetailRead {
    resource_name: String,
    redaction: RedactionConfig,
}

impl Command for ResourceDetailRead {
    type Out = Result<Option<ResourceDetail>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Self {
            resource_name,
            redaction,
        } = self;
        let targets: Vec<(bevy_ecs::component::ComponentId, Entity)> =
            world.resource_entities().iter().collect();
        for (comp_id, entity) in targets {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let short = TypeName(&full_name).short();
            if full_name != resource_name && short != resource_name {
                continue;
            }
            let size_bytes = info.layout().size() as u64;
            if world.get_entity(entity).is_err() {
                continue;
            }
            let Ok((reflected, redacted, value_json)) = ReflectedValueRead {
                entity,
                comp_id,
                redaction,
            }
            .apply(world);
            return Ok(Some(ResourceDetail {
                id: comp_id.index() as u64,
                source_file: SourcePath(&full_name).from_type_name(),
                name: full_name,
                short_name: short,
                reflected,
                redacted,
                size_bytes,
                value_json,
            }));
        }
        Ok(None)
    }
}

struct ReflectedValueRead {
    entity: Entity,
    comp_id: bevy_ecs::component::ComponentId,
    redaction: RedactionConfig,
}

impl Command for ReflectedValueRead {
    type Out = Result<(bool, bool, String), std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Ok(entity_ref) = world.get_entity(self.entity) else {
            return Ok((false, false, String::new()));
        };
        let Some(info) = world.components().get_info(self.comp_id) else {
            return Ok((false, false, String::new()));
        };
        let full_name = info.name().to_string();
        if bool::from(RedactedType {
            config: &self.redaction,
            type_id: info.type_id(),
            type_name: &full_name,
        }) {
            return Ok((
                false,
                true,
                RedactedTypePlaceholder::from(full_name.as_str()).0,
            ));
        }
        let registry = world.get_resource::<AppTypeRegistry>().cloned();
        let guard = registry.as_ref().map(|reg| reg.read());
        let Some(reflect_component) = info
            .type_id()
            .and_then(|id| guard.as_deref()?.get(id))
            .and_then(|reg| reg.data::<ReflectComponent>())
        else {
            return Ok((false, false, String::new()));
        };
        let Some(reflected) = reflect_component.reflect(entity_ref) else {
            return Ok((false, false, String::new()));
        };
        let encoded = ReflectedJson::from((&self.redaction, reflected.as_partial_reflect()));
        Ok((true, encoded.redacted, encoded.text))
    }
}

struct RelationshipsRead {
    entity: Entity,
}

impl Command for RelationshipsRead {
    type Out = Result<Vec<RelationshipLink>, std::convert::Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Ok(entity_ref) = world.get_entity(self.entity) else {
            return Ok(Vec::new());
        };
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
        Ok(links)
    }
}

#[derive(Clone, Copy)]
pub struct TypeName<'a>(pub &'a str);

impl TypeName<'_> {
    pub fn short(self) -> String {
        let mut output = String::with_capacity(self.0.len());
        let mut token = String::new();
        for ch in self.0.chars() {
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
}
