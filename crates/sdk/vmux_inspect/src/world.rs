use std::collections::{HashMap, HashSet};

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::component::StorageType;
use bevy_ecs::observer::Observer;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_ecs::schedule::Schedules;
use vmux_api::inspect::{
    ComponentCountRow, EntitySummaryRow, ObserverSummaryRow, ResourceSummaryRow,
    ScheduleSummaryRow, WorldInspectQuery, WorldPage, WorldSummary,
};

use crate::detail::TypeName;
use crate::redaction::{RedactionPolicy, RedactionRegistry};
use crate::{
    InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription, InspectWatchers,
};

pub(crate) struct WorldProbePlugin;

impl Plugin for WorldProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InspectWorldRequest>()
            .add_message::<InspectWorldResponse>()
            .add_systems(Update, collect_requests.in_set(InspectProbeUpdateSet))
            .add_systems(Last, collect.in_set(InspectProbeSet::Collect));
    }
}

#[derive(Message, Clone)]
pub struct InspectWorldRequest {
    pub correlation_id: u64,
    pub query: WorldInspectQuery,
}

#[derive(Message, Clone)]
pub struct InspectWorldResponse {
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
        let reqs: Vec<InspectWorldRequest> = world
            .resource_mut::<bevy_ecs::message::Messages<InspectWorldRequest>>()
            .drain()
            .collect();
        let active_watchers = self.0
            && world
                .get_resource::<InspectWatchers>()
                .is_some_and(|watchers| watchers.count > 0);
        let dirty_subs: Vec<(Entity, WorldInspectQuery)> = if active_watchers {
            let mut query = world.query::<(Entity, &InspectSubscription)>();
            query
                .iter(world)
                .filter(|(_, sub)| sub.dirty)
                .map(|(entity, sub)| (entity, sub.query.clone()))
                .collect()
        } else {
            Vec::new()
        };

        if reqs.is_empty() && dirty_subs.is_empty() {
            return;
        }

        let redaction = world
            .get_resource::<RedactionRegistry>()
            .cloned()
            .unwrap_or_default();

        let mut work: Vec<(Option<u64>, Option<Entity>, WorldInspectQuery)> = Vec::new();
        for req in reqs {
            work.push((Some(req.correlation_id), None, req.query));
        }
        for (page, query) in dirty_subs {
            work.push((None, Some(page), query));
        }

        for (corr, page_entity, query) in work {
            let page = WorldPageReader {
                world,
                redaction: &redaction,
            }
            .read(&query);
            if let Some(correlation_id) = corr {
                world.write_message(InspectWorldResponse {
                    correlation_id,
                    page,
                });
            } else if let Some(entity) = page_entity
                && let Some(mut proj) = world.get_mut::<InspectProjection>(entity)
            {
                proj.world = page;
            }
        }
    }
}

struct WorldPageReader<'a> {
    world: &'a World,
    redaction: &'a RedactionRegistry,
}

impl WorldPageReader<'_> {
    fn read(&self, query: &WorldInspectQuery) -> WorldPage {
        let registry = self.world.get_resource::<AppTypeRegistry>().cloned();
        let search = query.search.trim().to_ascii_lowercase();
        let component_filter = query
            .component_filter
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let plugin_owner = query
            .plugin_owner
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);

        let (
            total_entities,
            archetype_count,
            observer_count,
            component_counts,
            mut matched_entities,
        ) = ArchetypeScanner {
            world: self.world,
            search: &search,
            component_filter: component_filter.as_deref(),
            plugin_owner: plugin_owner.as_deref(),
        }
        .scan();

        matched_entities.sort_by_cached_key(|&entity| {
            let name = self
                .world
                .get::<Name>(entity)
                .map(|name| name.as_str())
                .filter(|name| !name.is_empty());
            (name.is_none(), name.unwrap_or(""), entity.to_bits())
        });
        let total_matching = matched_entities.len() as u64;
        let offset = query.offset as usize;
        let limit = query.effective_limit();
        let entity_reader = EntityReader(self.world);
        let entities = matched_entities
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|entity| entity_reader.summarize(entity))
            .collect();

        let catalog = WorldCatalogReader {
            world: self.world,
            registry: registry.as_ref(),
            redaction: self.redaction,
        };
        let top_components = catalog.top_components(&component_counts);
        let resources = catalog.resources(&search);
        let introspection = WorldIntrospectionReader(self.world);
        let schedules = introspection.schedules(&search);
        let observers = introspection.observers(&search);

        let summary = WorldSummary {
            entity_count: total_entities,
            archetype_count,
            component_type_count: component_counts.len() as u64,
            resource_count: resources.len() as u64,
            schedule_count: schedules.len() as u32,
            observer_count: observer_count.max(observers.len() as u32),
            change_tick: self.world.read_change_tick().get(),
            top_components,
        };

        WorldPage {
            summary,
            entities,
            total_matching,
            offset: query.offset,
            limit: limit as u32,
            resources,
            schedules,
            observers,
        }
    }
}

struct ArchetypeScanner<'a> {
    world: &'a World,
    search: &'a str,
    component_filter: Option<&'a str>,
    plugin_owner: Option<&'a str>,
}

impl ArchetypeScanner<'_> {
    fn scan(
        &self,
    ) -> (
        u64,
        u64,
        u32,
        HashMap<bevy_ecs::component::ComponentId, u64>,
        Vec<Entity>,
    ) {
        let resource_entities: HashSet<Entity> = self
            .world
            .resource_entities()
            .iter()
            .map(|(_, entity)| entity)
            .collect();
        let observer_id = self.world.components().component_id::<Observer>();
        let entity_reader = EntityReader(self.world);

        let mut component_counts: HashMap<bevy_ecs::component::ComponentId, u64> = HashMap::new();
        let mut total_entities: u64 = 0;
        let mut archetype_count: u64 = 0;
        let mut matched_entities: Vec<Entity> = Vec::new();
        let mut observer_count: u32 = 0;

        for archetype in self.world.archetypes().iter() {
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
            for &comp_id in archetype.components() {
                *component_counts.entry(comp_id).or_insert(0) += non_resource;
            }
            if !self.matches_filters(archetype.components()) {
                continue;
            }
            for entry in archetype.entities() {
                let entity = entry.id();
                if resource_entities.contains(&entity) {
                    continue;
                }
                if self.search.is_empty() || entity_reader.matches_search(entity, self.search) {
                    matched_entities.push(entity);
                }
            }
        }
        (
            total_entities,
            archetype_count,
            observer_count,
            component_counts,
            matched_entities,
        )
    }

    fn matches_filters(&self, components: &[bevy_ecs::component::ComponentId]) -> bool {
        if let Some(needle) = self.component_filter {
            let matched = components.iter().any(|&id| {
                self.world.components().get_info(id).is_some_and(|info| {
                    let full = info.name().to_string();
                    TypeName(&full).short().eq_ignore_ascii_case(needle)
                        || full.eq_ignore_ascii_case(needle)
                })
            });
            if !matched {
                return false;
            }
        }
        if let Some(owner) = self.plugin_owner {
            let matched = components.iter().any(|&id| {
                self.world
                    .components()
                    .get_info(id)
                    .is_some_and(|info| info.name().to_ascii_lowercase().contains(owner))
            });
            if !matched {
                return false;
            }
        }
        true
    }
}

struct EntityReader<'a>(&'a World);

impl EntityReader<'_> {
    fn matches_search(&self, entity: Entity, search: &str) -> bool {
        let Ok(entity_ref) = self.0.get_entity(entity) else {
            return false;
        };
        if entity.index().to_string().contains(search)
            || entity.to_bits().to_string().contains(search)
        {
            return true;
        }
        if let Some(name) = entity_ref.get::<Name>()
            && name.as_str().to_ascii_lowercase().contains(search)
        {
            return true;
        }
        for &comp_id in entity_ref.archetype().components() {
            if let Some(info) = self.0.components().get_info(comp_id)
                && info.name().to_ascii_lowercase().contains(search)
            {
                return true;
            }
        }
        false
    }

    fn summarize(&self, entity: Entity) -> EntitySummaryRow {
        let Ok(entity_ref) = self.0.get_entity(entity) else {
            return EntitySummaryRow {
                entity: entity.to_bits(),
                name: format!("Entity({})", entity.index()),
                component_count: 0,
                components: Vec::new(),
                parent: None,
                child_count: 0,
            };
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
            if let Some(info) = self.0.components().get_info(comp_id) {
                components.push(TypeName(&info.name()).short());
            }
        }
        let component_count = components.len() as u32;
        components.sort();
        components.dedup();
        EntitySummaryRow {
            entity: entity.to_bits(),
            name,
            component_count,
            components,
            parent,
            child_count,
        }
    }
}

struct WorldCatalogReader<'a> {
    world: &'a World,
    registry: Option<&'a AppTypeRegistry>,
    redaction: &'a RedactionRegistry,
}

impl WorldCatalogReader<'_> {
    fn top_components(
        &self,
        counts: &HashMap<bevy_ecs::component::ComponentId, u64>,
    ) -> Vec<ComponentCountRow> {
        let guard = self.registry.map(|reg| reg.read());
        let mut rows = Vec::with_capacity(counts.len());
        for (&comp_id, &entity_count) in counts {
            let Some(info) = self.world.components().get_info(comp_id) else {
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
                short_name: TypeName(&full_name).short(),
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
        rows
    }

    fn resources(&self, search: &str) -> Vec<ResourceSummaryRow> {
        let guard = self.registry.map(|reg| reg.read());
        let mut rows = Vec::new();
        for (comp_id, _entity) in self.world.resource_entities().iter() {
            let Some(info) = self.world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            if !search.is_empty() && !full_name.to_ascii_lowercase().contains(search) {
                continue;
            }
            let redacted =
                RedactionPolicy(self.redaction).is_type_redacted(info.type_id(), &full_name);
            let reflected = !redacted
                && info
                    .type_id()
                    .and_then(|id| guard.as_deref()?.get(id))
                    .is_some_and(|reg| reg.data::<ReflectComponent>().is_some());
            rows.push(ResourceSummaryRow {
                id: comp_id.index() as u64,
                short_name: TypeName(&full_name).short(),
                name: full_name,
                reflected,
                redacted,
                size_bytes: info.layout().size() as u64,
            });
        }
        rows.sort_by(|left, right| left.short_name.cmp(&right.short_name));
        rows
    }
}

struct WorldIntrospectionReader<'a>(&'a World);

impl WorldIntrospectionReader<'_> {
    fn schedules(&self, search: &str) -> Vec<ScheduleSummaryRow> {
        let Some(schedules) = self.0.get_resource::<Schedules>() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for (label, schedule) in schedules.iter() {
            let label_str = format!("{label:?}");
            let mut systems = Vec::new();
            if let Ok(iter) = schedule.systems() {
                for (_, system) in iter {
                    let name = TypeName(&system.name()).short();
                    if search.is_empty()
                        || label_str.to_ascii_lowercase().contains(search)
                        || name.to_ascii_lowercase().contains(search)
                    {
                        systems.push(name);
                    }
                }
            }
            let system_count = schedule.systems_len() as u32;
            if !search.is_empty()
                && !label_str.to_ascii_lowercase().contains(search)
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
        rows
    }

    fn observers(&self, search: &str) -> Vec<ObserverSummaryRow> {
        let Some(observer_id) = self.0.components().component_id::<Observer>() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for archetype in self.0.archetypes().iter() {
            if !archetype.contains(observer_id) {
                continue;
            }
            for entry in archetype.entities() {
                let entity = entry.id();
                let Ok(entity_ref) = self.0.get_entity(entity) else {
                    continue;
                };
                let Some(observer) = entity_ref.get::<Observer>() else {
                    continue;
                };
                let name = TypeName(&observer.system_name()).short();
                if !search.is_empty() && !name.to_ascii_lowercase().contains(search) {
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
        rows
    }
}
