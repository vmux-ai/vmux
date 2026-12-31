use std::collections::HashSet;
use std::convert::Infallible;

use bevy_ecs::component::{ComponentInfo, Components};
use bevy_ecs::observer::Observer;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::TypeRegistry;
use vmux_api::inspect::{
    EntitySummaryRow, SnapshotComponentEntry, SnapshotData, SnapshotEntityEntry,
    SnapshotResourceEntry,
};
use vmux_ecs::Uuid;

use crate::SnapshotRecord;
use crate::detail::TypeName;
use crate::redaction::{RedactedType, RedactedTypePlaceholder, RedactionConfig};
use crate::reflect::ReflectedJson;

const MAX_CAPTURED_ENTITIES: usize = 2000;

pub(super) struct CaptureSnapshotCommand {
    pub(super) id: String,
    pub(super) redaction: RedactionConfig,
}

impl Command for CaptureSnapshotCommand {
    type Out = Result<SnapshotData, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let registry = world.get_resource::<AppTypeRegistry>().cloned();
        let guard = registry.as_ref().map(|reg| reg.read());
        let mut entities = Vec::new();
        let mut resources = Vec::new();
        let mut byte_size: u64 = 0;

        let resource_entities: HashSet<Entity> = world
            .resource_entities()
            .iter()
            .map(|(_, entity)| entity)
            .collect();
        let observer_id = world.components().component_id::<Observer>();

        for archetype in world.archetypes().iter() {
            if archetype.is_empty() || observer_id.is_some_and(|obs_id| archetype.contains(obs_id))
            {
                continue;
            }
            for entry in archetype.entities() {
                if entities.len() >= MAX_CAPTURED_ENTITIES {
                    break;
                }
                let entity = entry.id();
                if resource_entities.contains(&entity) {
                    continue;
                }
                let Ok(entity_ref) = world.get_entity(entity) else {
                    continue;
                };
                if let Some((item, size)) = Option::from(SnapshotEntityCapture {
                    entity_ref,
                    components: world.components(),
                    registry: guard.as_deref(),
                    redaction: &self.redaction,
                }) {
                    byte_size += size;
                    entities.push(item);
                }
            }
        }

        for (comp_id, entity) in world.resource_entities().iter() {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let Ok(entity_ref) = world.get_entity(entity) else {
                continue;
            };
            let name = info.name().to_string();
            let value = String::from(SnapshotValueSource {
                entity_ref,
                info,
                registry: guard.as_deref(),
                redaction: &self.redaction,
            });
            byte_size += (name.len() + value.len()) as u64;
            resources.push(SnapshotResourceEntry {
                name,
                value_json: value,
            });
        }

        let trace_sequence = world
            .query::<&crate::TraceSession>()
            .iter(world)
            .next()
            .map_or(0, |session| session.next_sequence);
        Ok(SnapshotData {
            id: self.id,
            trace_sequence,
            entities,
            resources,
            byte_size,
        })
    }
}

struct SnapshotEntityCapture<'a> {
    entity_ref: EntityRef<'a>,
    components: &'a Components,
    registry: Option<&'a TypeRegistry>,
    redaction: &'a RedactionConfig,
}

impl From<SnapshotEntityCapture<'_>> for Option<(SnapshotEntityEntry, u64)> {
    fn from(capture: SnapshotEntityCapture<'_>) -> Self {
        let SnapshotEntityCapture {
            entity_ref,
            components: components_info,
            registry,
            redaction,
        } = capture;
        if entity_ref.contains::<SnapshotRecord>() {
            return None;
        }
        let entity = entity_ref.id();
        let name = entity_ref
            .get::<Name>()
            .map(|name| name.as_str().to_string())
            .unwrap_or_else(|| format!("Entity({})", entity.index()));
        let key = entity_ref
            .get::<Uuid>()
            .map(|uuid| format!("uuid:{}", uuid.0))
            .unwrap_or_else(|| format!("entity:{}", entity.to_bits()));

        let mut components = Vec::new();
        let mut short_names = Vec::new();
        let mut size = (key.len() + name.len()) as u64;

        for &comp_id in entity_ref.archetype().components() {
            let Some(info) = components_info.get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let short = String::from(TypeName(&full_name));
            let value = String::from(SnapshotValueSource {
                entity_ref,
                info,
                registry,
                redaction,
            });
            size += (full_name.len() + value.len()) as u64;
            components.push(SnapshotComponentEntry {
                name: full_name,
                value_json: value,
            });
            if short_names.len() < 8 {
                short_names.push(short);
            }
        }

        let parent = entity_ref.get::<ChildOf>().map(|p| p.parent().to_bits());
        let child_count = entity_ref
            .get::<Children>()
            .map(|c| c.len() as u32)
            .unwrap_or(0);
        let summary = EntitySummaryRow {
            entity: entity.to_bits(),
            name: name.clone(),
            component_count: components.len() as u32,
            components: short_names,
            parent,
            child_count,
        };
        Some((
            SnapshotEntityEntry {
                key,
                entity: entity.to_bits(),
                name,
                components,
                summary,
            },
            size,
        ))
    }
}

struct SnapshotValueSource<'a> {
    entity_ref: EntityRef<'a>,
    info: &'a ComponentInfo,
    registry: Option<&'a TypeRegistry>,
    redaction: &'a RedactionConfig,
}

impl From<SnapshotValueSource<'_>> for String {
    fn from(source: SnapshotValueSource<'_>) -> Self {
        let full_name = source.info.name().to_string();
        if bool::from(RedactedType {
            config: source.redaction,
            type_id: source.info.type_id(),
            type_name: &full_name,
        }) {
            return RedactedTypePlaceholder::from(full_name.as_str()).0;
        }
        let Some(reflect_component) = source
            .info
            .type_id()
            .and_then(|id| source.registry?.get(id))
            .and_then(|reg| reg.data::<ReflectComponent>())
        else {
            return format!("<opaque {}B>", source.info.layout().size());
        };
        let Some(reflected) = reflect_component.reflect(source.entity_ref) else {
            return format!("<opaque {}B>", source.info.layout().size());
        };
        ReflectedJson::from((source.redaction, reflected.as_partial_reflect())).text
    }
}
