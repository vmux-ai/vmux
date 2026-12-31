use std::collections::{HashMap, HashSet};
use std::convert::Infallible;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::{
    component::{ComponentId, StorageType},
    observer::Observer,
    prelude::*,
    reflect::{AppTypeRegistry, ReflectComponent},
    schedule::Schedules,
};
use vmux_api::inspect::{
    ComponentCountRow, EntitySummaryRow, ObserverSummaryRow, ResourceSummaryRow,
    ScheduleSummaryRow, WorldInspectQuery, WorldPage, WorldSummary,
};

use crate::detail::TypeName;
use crate::redaction::{RedactedType, RedactionConfig};
use crate::{InspectProbeSet, InspectProbeUpdateSet, Projection, Subscription, Watchers};

pub(crate) struct WorldProbePlugin;

impl Plugin for WorldProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WorldRequest>()
            .add_message::<WorldResponse>()
            .add_systems(Update, collect_requests.in_set(InspectProbeUpdateSet))
            .add_systems(Last, collect.in_set(InspectProbeSet::Collect));
    }
}

#[derive(Message, Clone)]
pub struct WorldRequest {
    pub correlation_id: u64,
    pub query: WorldInspectQuery,
}

#[derive(Message, Clone)]
pub struct WorldResponse {
    pub correlation_id: u64,
    pub page: WorldPage,
}

fn collect_requests(world: &mut World) {
    WorldProbe(false).apply(world);
}

fn collect(world: &mut World) {
    WorldProbe(true).apply(world);
}

struct WorldProbe(bool);

impl Command for WorldProbe {
    type Out = ();

    fn apply(self, world: &mut World) {
        let reqs: Vec<WorldRequest> = world
            .resource_mut::<Messages<WorldRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .query::<&Watchers>()
                .iter(world)
                .next()
                .is_some_and(|w| w.count > 0);
        let dirty_subs: Vec<_> = if active_watchers {
            world
                .query::<(Entity, &Subscription)>()
                .iter(world)
                .filter(|(_, s)| s.dirty)
                .map(|(e, s)| (e, s.query.clone()))
                .collect()
        } else {
            Vec::new()
        };
        if reqs.is_empty() && dirty_subs.is_empty() {
            return;
        }
        let redaction = world
            .query::<&RedactionConfig>()
            .iter(world)
            .next()
            .cloned()
            .unwrap_or_default();
        for req in reqs {
            let Ok(page) = ReadWorldPage {
                query: req.query,
                redaction: redaction.clone(),
            }
            .apply(world);
            world.write_message(WorldResponse {
                correlation_id: req.correlation_id,
                page,
            });
        }
        for (entity, query) in dirty_subs {
            let Ok(page) = ReadWorldPage {
                query,
                redaction: redaction.clone(),
            }
            .apply(world);
            if let Some(mut proj) = world.get_mut::<Projection>(entity) {
                proj.world = page;
            }
        }
    }
}

struct ReadWorldPage {
    query: WorldInspectQuery,
    redaction: RedactionConfig,
}

impl Command for ReadWorldPage {
    type Out = Result<WorldPage, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let registry = world.get_resource::<AppTypeRegistry>().cloned();
        let search = self.query.search.trim().to_ascii_lowercase();
        let component_filter = self
            .query
            .component_filter
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let plugin_owner = self
            .query
            .plugin_owner
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let Ok((total_entities, archetype_count, observer_count, component_counts, mut matched)) =
            ArchetypeScan {
                search: search.clone(),
                component_filter,
                plugin_owner,
            }
            .apply(world);

        matched.sort_by_cached_key(|&entity| {
            let name = world
                .get::<Name>(entity)
                .map(Name::as_str)
                .filter(|name| !name.is_empty());
            (name.is_none(), name.unwrap_or(""), entity.to_bits())
        });
        let total_matching = matched.len() as u64;
        let limit = usize::from(&self.query);
        let page_entities: Vec<Entity> = matched
            .into_iter()
            .skip(self.query.offset as usize)
            .take(limit)
            .collect();
        let mut entities = Vec::with_capacity(page_entities.len());
        for entity in page_entities {
            let Ok(summary) = EntitySummaryRead(entity).apply(world);
            entities.push(summary);
        }

        let component_type_count = component_counts.len() as u64;
        let Ok(top_components) = TopComponentsRead {
            counts: component_counts,
            registry: registry.clone(),
        }
        .apply(world);
        let Ok(resources) = ResourcesRead {
            search: search.clone(),
            registry,
            redaction: self.redaction,
        }
        .apply(world);
        let Ok(schedules) = SchedulesRead(search.clone()).apply(world);
        let Ok(observers) = ObserversRead(search).apply(world);
        Ok(WorldPage {
            summary: WorldSummary {
                entity_count: total_entities,
                archetype_count,
                component_type_count,
                resource_count: resources.len() as u64,
                schedule_count: schedules.len() as u32,
                observer_count: observer_count.max(observers.len() as u32),
                change_tick: world.read_change_tick().get(),
                top_components,
            },
            entities,
            total_matching,
            offset: self.query.offset,
            limit: limit as u32,
            resources,
            schedules,
            observers,
        })
    }
}

struct ArchetypeScan {
    search: String,
    component_filter: Option<String>,
    plugin_owner: Option<String>,
}

impl Command for ArchetypeScan {
    type Out = Result<(u64, u64, u32, HashMap<ComponentId, u64>, Vec<Entity>), Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let resource_entities: HashSet<Entity> = world
            .resource_entities()
            .iter()
            .map(|(_, entity)| entity)
            .collect();
        let observer_id = world.components().component_id::<Observer>();

        let mut component_counts: HashMap<ComponentId, u64> = HashMap::new();
        let mut total_entities: u64 = 0;
        let mut archetype_count: u64 = 0;
        let mut matched_entities: Vec<Entity> = Vec::new();
        let mut observer_count: u32 = 0;

        for archetype in world.archetypes().iter() {
            if archetype.is_empty() {
                continue;
            }
            if let Some(obs_id) = observer_id
                && archetype.contains(obs_id)
            {
                observer_count = observer_count.saturating_add(archetype.len());
                continue;
            }
            let non_resource: u64 = archetype
                .entities()
                .iter()
                .filter(|entry| !resource_entities.contains(&entry.id()))
                .count() as u64;
            if non_resource == 0 {
                continue;
            }
            total_entities += non_resource;
            archetype_count += 1;
            let components = archetype.components();
            for &comp_id in components {
                *component_counts.entry(comp_id).or_insert(0) += non_resource;
            }
            if let Some(needle) = self.component_filter.as_deref() {
                let matched = components.iter().any(|&id| {
                    world.components().get_info(id).is_some_and(|info| {
                        let full = info.name().to_string();
                        String::from(TypeName(&full)).eq_ignore_ascii_case(needle)
                            || full.eq_ignore_ascii_case(needle)
                    })
                });
                if !matched {
                    continue;
                }
            }
            if let Some(owner) = self.plugin_owner.as_deref() {
                let matched = components.iter().any(|&id| {
                    world
                        .components()
                        .get_info(id)
                        .is_some_and(|info| info.name().to_ascii_lowercase().contains(owner))
                });
                if !matched {
                    continue;
                }
            }
            for entry in archetype.entities() {
                let entity = entry.id();
                if resource_entities.contains(&entity) {
                    continue;
                }
                if self.search.is_empty() {
                    matched_entities.push(entity);
                    continue;
                }
                let Ok(entity_ref) = world.get_entity(entity) else {
                    continue;
                };
                let matches = entity.index().to_string().contains(&self.search)
                    || entity.to_bits().to_string().contains(&self.search)
                    || entity_ref.get::<Name>().is_some_and(|name| {
                        name.as_str().to_ascii_lowercase().contains(&self.search)
                    })
                    || entity_ref.archetype().components().iter().any(|&comp_id| {
                        world.components().get_info(comp_id).is_some_and(|info| {
                            info.name().to_ascii_lowercase().contains(&self.search)
                        })
                    });
                if matches {
                    matched_entities.push(entity);
                }
            }
        }
        Ok((
            total_entities,
            archetype_count,
            observer_count,
            component_counts,
            matched_entities,
        ))
    }
}

struct EntitySummaryRead(Entity);

impl Command for EntitySummaryRead {
    type Out = Result<EntitySummaryRow, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let entity = self.0;
        let Ok(entity_ref) = world.get_entity(entity) else {
            return Ok(EntitySummaryRow {
                entity: entity.to_bits(),
                name: format!("Entity({})", entity.index()),
                component_count: 0,
                components: Vec::new(),
                parent: None,
                child_count: 0,
            });
        };
        let name = entity_ref
            .get::<Name>()
            .map(|name| name.as_str().to_string())
            .unwrap_or_else(|| format!("Entity({})", entity.index()));
        let parent = entity_ref
            .get::<ChildOf>()
            .map(|parent| parent.parent().to_bits());
        let child_count = entity_ref
            .get::<Children>()
            .map(|children| children.len() as u32)
            .unwrap_or(0);
        let mut components = Vec::new();
        for &comp_id in entity_ref.archetype().components() {
            if let Some(info) = world.components().get_info(comp_id) {
                components.push(String::from(TypeName(&info.name())));
            }
        }
        let component_count = components.len() as u32;
        components.sort();
        components.dedup();
        Ok(EntitySummaryRow {
            entity: entity.to_bits(),
            name,
            component_count,
            components,
            parent,
            child_count,
        })
    }
}

struct TopComponentsRead {
    counts: HashMap<ComponentId, u64>,
    registry: Option<AppTypeRegistry>,
}

impl Command for TopComponentsRead {
    type Out = Result<Vec<ComponentCountRow>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let guard = self.registry.as_ref().map(|reg| reg.read());
        let mut rows = Vec::with_capacity(self.counts.len());
        for (comp_id, entity_count) in self.counts {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let reflected = info
                .type_id()
                .and_then(|id| guard.as_deref()?.get(id))
                .is_some_and(|reg| reg.data::<ReflectComponent>().is_some());
            let storage = match info.storage_type() {
                StorageType::Table => "Table",
                StorageType::SparseSet => "SparseSet",
            }
            .to_string();
            rows.push(ComponentCountRow {
                id: comp_id.index() as u64,
                short_name: String::from(TypeName(&full_name)),
                name: full_name,
                entity_count,
                storage,
                reflected,
            });
        }
        rows.sort_by(|left, right| {
            right
                .entity_count
                .cmp(&left.entity_count)
                .then_with(|| left.short_name.cmp(&right.short_name))
        });
        rows.truncate(48);
        Ok(rows)
    }
}

struct ResourcesRead {
    search: String,
    registry: Option<AppTypeRegistry>,
    redaction: RedactionConfig,
}

impl Command for ResourcesRead {
    type Out = Result<Vec<ResourceSummaryRow>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let guard = self.registry.as_ref().map(|reg| reg.read());
        let mut rows = Vec::new();
        for (comp_id, _entity) in world.resource_entities().iter() {
            let Some(info) = world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            if !self.search.is_empty() && !full_name.to_ascii_lowercase().contains(&self.search) {
                continue;
            }
            let redacted = bool::from(RedactedType {
                config: &self.redaction,
                type_id: info.type_id(),
                type_name: &full_name,
            });
            let reflected = !redacted
                && info
                    .type_id()
                    .and_then(|id| guard.as_deref()?.get(id))
                    .is_some_and(|reg| reg.data::<ReflectComponent>().is_some());
            rows.push(ResourceSummaryRow {
                id: comp_id.index() as u64,
                short_name: String::from(TypeName(&full_name)),
                name: full_name,
                reflected,
                redacted,
                size_bytes: info.layout().size() as u64,
            });
        }
        rows.sort_by(|left, right| left.short_name.cmp(&right.short_name));
        Ok(rows)
    }
}

struct SchedulesRead(String);

impl Command for SchedulesRead {
    type Out = Result<Vec<ScheduleSummaryRow>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Some(schedules) = world.get_resource::<Schedules>() else {
            return Ok(Vec::new());
        };
        let mut rows = Vec::new();
        for (label, schedule) in schedules.iter() {
            let label_str = format!("{label:?}");
            let mut systems = Vec::new();
            if let Ok(iter) = schedule.systems() {
                for (_, system) in iter {
                    let name = String::from(TypeName(&system.name()));
                    if self.0.is_empty()
                        || label_str.to_ascii_lowercase().contains(&self.0)
                        || name.to_ascii_lowercase().contains(&self.0)
                    {
                        systems.push(name);
                    }
                }
            }
            let system_count = schedule.systems_len() as u32;
            if !self.0.is_empty()
                && !label_str.to_ascii_lowercase().contains(&self.0)
                && systems.is_empty()
            {
                continue;
            }
            systems.truncate(128);
            rows.push(ScheduleSummaryRow {
                label: label_str,
                system_count,
                systems,
            });
        }
        rows.sort_by(|left, right| left.label.cmp(&right.label));
        Ok(rows)
    }
}

struct ObserversRead(String);

impl Command for ObserversRead {
    type Out = Result<Vec<ObserverSummaryRow>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Some(observer_id) = world.components().component_id::<Observer>() else {
            return Ok(Vec::new());
        };
        let mut rows = Vec::new();
        for archetype in world.archetypes().iter() {
            if !archetype.contains(observer_id) {
                continue;
            }
            for entry in archetype.entities() {
                let entity = entry.id();
                let Ok(entity_ref) = world.get_entity(entity) else {
                    continue;
                };
                let Some(observer) = entity_ref.get::<Observer>() else {
                    continue;
                };
                let name = String::from(TypeName(&observer.system_name()));
                if !self.0.is_empty() && !name.to_ascii_lowercase().contains(&self.0) {
                    continue;
                }
                let watch_target = observer
                    .descriptor()
                    .entities()
                    .first()
                    .map(|target| target.to_bits());
                rows.push(ObserverSummaryRow {
                    entity: entity.to_bits(),
                    name,
                    watch_target,
                });
            }
        }
        rows.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.entity.cmp(&right.entity))
        });
        rows.truncate(256);
        Ok(rows)
    }
}
