use std::collections::HashSet;
use std::sync::Arc;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::observer::Observer;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use uuid::Uuid as RawUuid;
use vmux_api::inspect::{
    EntitySummaryRow, SnapshotComponentEntry, SnapshotData, SnapshotEntityEntry,
    SnapshotResourceEntry, SnapshotSummary,
};
use vmux_ecs::{CreatedAt, Uuid};

use crate::detail::short_type_name;
use crate::redaction::RedactionRegistry;
use crate::reflect;
use crate::{
    CapturedSnapshot, InspectProbeSet, InspectProbeUpdateSet, InspectProjection,
    InspectSubscription, InspectWatchers, SnapshotRecord,
};

pub const MAX_SNAPSHOTS: usize = 8;
pub const MAX_PINNED: usize = 2;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const MAX_CAPTURED_ENTITIES: usize = 2000;

pub(crate) struct SnapshotProbePlugin;

impl Plugin for SnapshotProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InspectSnapshotCaptureRequest>()
            .add_message::<InspectSnapshotCaptured>()
            .add_message::<InspectSnapshotDeleteRequest>()
            .add_message::<InspectSnapshotDeleted>()
            .add_message::<InspectSnapshotPinRequest>()
            .add_message::<InspectSnapshotPinned>()
            .add_message::<InspectSnapshotsListRequest>()
            .add_message::<InspectSnapshotsListed>()
            .add_message::<InspectDiffPrepareRequest>()
            .add_message::<InspectDiffPrepared>()
            .add_systems(Update, apply.in_set(InspectProbeUpdateSet))
            .add_systems(Last, finish.in_set(InspectProbeSet::Finish));
    }
}

#[derive(Message, Clone)]
pub struct InspectSnapshotCaptureRequest {
    pub correlation_id: u64,
    pub label: Option<String>,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotCaptured {
    pub correlation_id: u64,
    pub result: Result<SnapshotSummary, String>,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotDeleteRequest {
    pub correlation_id: u64,
    pub id: String,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotDeleted {
    pub correlation_id: u64,
    pub id: String,
    pub deleted: bool,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotPinRequest {
    pub correlation_id: u64,
    pub id: String,
    pub pinned: bool,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotPinned {
    pub correlation_id: u64,
    pub result: Result<bool, String>,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotsListRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct InspectSnapshotsListed {
    pub correlation_id: u64,
    pub snapshots: Vec<SnapshotSummary>,
}

#[derive(Message, Clone)]
pub struct InspectDiffPrepareRequest {
    pub correlation_id: u64,
    pub before_id: String,
    pub after_id: Option<String>,
    pub live: bool,
}

#[derive(Message, Clone)]
pub struct InspectDiffPrepared {
    pub correlation_id: u64,
    pub result: Result<(Arc<SnapshotData>, Arc<SnapshotData>), String>,
}

fn apply(world: &mut World) {
    let captures: Vec<InspectSnapshotCaptureRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotCaptureRequest>>()
        .drain()
        .collect();
    let deletes: Vec<InspectSnapshotDeleteRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotDeleteRequest>>()
        .drain()
        .collect();
    let pins: Vec<InspectSnapshotPinRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotPinRequest>>()
        .drain()
        .collect();
    let lists: Vec<InspectSnapshotsListRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotsListRequest>>()
        .drain()
        .collect();
    let diffs: Vec<InspectDiffPrepareRequest> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectDiffPrepareRequest>>()
        .drain()
        .collect();

    if captures.is_empty()
        && deletes.is_empty()
        && pins.is_empty()
        && lists.is_empty()
        && diffs.is_empty()
    {
        return;
    }

    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();

    for req in captures {
        let id = format!("snap-{}", &RawUuid::new_v4().simple().to_string()[..8]);
        let data = capture_data(world, id.clone(), &redaction);
        let result = commit_snapshot(world, id, req.label, data);
        world.write_message(InspectSnapshotCaptured {
            correlation_id: req.correlation_id,
            result,
        });
    }

    for req in deletes {
        let deleted = delete_snapshot(world, &req.id);
        world.write_message(InspectSnapshotDeleted {
            correlation_id: req.correlation_id,
            id: req.id,
            deleted,
        });
    }

    for req in pins {
        let result = pin_snapshot(world, &req.id, req.pinned);
        world.write_message(InspectSnapshotPinned {
            correlation_id: req.correlation_id,
            result,
        });
    }

    for req in lists {
        let snapshots = list_snapshots(world);
        world.write_message(InspectSnapshotsListed {
            correlation_id: req.correlation_id,
            snapshots,
        });
    }

    for req in diffs {
        let result = match find_payload(world, &req.before_id) {
            None => Err(format!("snapshot not found: {}", req.before_id)),
            Some(before) => {
                let after = if req.live {
                    Ok(Arc::new(capture_data(
                        world,
                        "live".to_string(),
                        &redaction,
                    )))
                } else if let Some(ref after_id) = req.after_id {
                    find_payload(world, after_id)
                        .ok_or_else(|| format!("snapshot not found: {after_id}"))
                } else {
                    Err("select a target snapshot or live world to diff".to_string())
                };
                after.map(|after| (before, after))
            }
        };
        world.write_message(InspectDiffPrepared {
            correlation_id: req.correlation_id,
            result,
        });
    }
}

fn finish(world: &mut World) {
    if !world
        .get_resource::<InspectWatchers>()
        .is_some_and(InspectWatchers::is_active)
    {
        return;
    }
    let dirty_subs: Vec<Entity> = {
        let mut query = world.query::<(Entity, &InspectSubscription)>();
        query
            .iter(world)
            .filter(|(_, sub)| sub.dirty)
            .map(|(entity, _)| entity)
            .collect()
    };
    if dirty_subs.is_empty() {
        return;
    }
    let snapshots = {
        let mut query = world.query::<(&SnapshotRecord, &CreatedAt)>();
        let mut rows: Vec<SnapshotSummary> = query
            .iter(world)
            .map(|(record, created_at)| record.summary(*created_at))
            .collect();
        rows.sort_by_key(|right| std::cmp::Reverse(right.created_at_ms));
        rows
    };
    for entity in dirty_subs {
        if let Some(mut proj) = world.get_mut::<InspectProjection>(entity) {
            proj.snapshots = snapshots.clone();
            proj.revision = proj.revision.wrapping_add(1);
        }
        if let Some(mut sub) = world.get_mut::<InspectSubscription>(entity) {
            sub.dirty = false;
        }
    }
}

fn capture_data(world: &World, id: String, redaction: &RedactionRegistry) -> SnapshotData {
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
        if archetype.is_empty() {
            continue;
        }
        if let Some(obs_id) = observer_id
            && archetype.contains(obs_id)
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
            if let Some((item, size)) = capture_entity(world, entity, guard.as_deref(), redaction) {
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
        let value = encode_value(entity_ref, info, guard.as_deref(), redaction);
        byte_size += (name.len() + value.len()) as u64;
        resources.push(SnapshotResourceEntry {
            name,
            value_json: value,
        });
    }

    let trace_sequence = world
        .get_resource::<crate::TraceSession>()
        .map_or(0, |session| session.next_sequence);
    SnapshotData {
        id,
        trace_sequence,
        entities,
        resources,
        byte_size,
    }
}

fn capture_entity(
    world: &World,
    entity: Entity,
    registry: Option<&bevy_reflect::TypeRegistry>,
    redaction: &RedactionRegistry,
) -> Option<(SnapshotEntityEntry, u64)> {
    let entity_ref = world.get_entity(entity).ok()?;
    if entity_ref.contains::<SnapshotRecord>() {
        return None;
    }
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
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let full_name = info.name().to_string();
        let short = short_type_name(&full_name);
        let value = encode_component_value(entity_ref, info, registry, redaction);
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

fn encode_value(
    entity_ref: EntityRef<'_>,
    info: &bevy_ecs::component::ComponentInfo,
    registry: Option<&bevy_reflect::TypeRegistry>,
    redaction: &RedactionRegistry,
) -> String {
    let full_name = info.name().to_string();
    if redaction.is_type_redacted(info.type_id(), &full_name) {
        return RedactionRegistry::redacted_type_placeholder(&full_name);
    }
    let Some(reflect_component) = info
        .type_id()
        .and_then(|id| registry?.get(id))
        .and_then(|reg| reg.data::<ReflectComponent>())
    else {
        return format!("<opaque {}B>", info.layout().size());
    };
    let Some(reflected) = reflect_component.reflect(entity_ref) else {
        return format!("<opaque {}B>", info.layout().size());
    };
    reflect::to_json_string(reflected.as_partial_reflect(), redaction).0
}

fn encode_component_value(
    entity_ref: EntityRef<'_>,
    info: &bevy_ecs::component::ComponentInfo,
    registry: Option<&bevy_reflect::TypeRegistry>,
    redaction: &RedactionRegistry,
) -> String {
    let full_name = info.name().to_string();
    if redaction.is_type_redacted(info.type_id(), &full_name) {
        return RedactionRegistry::redacted_type_placeholder(&full_name);
    }
    let Some(reflect_component) = info
        .type_id()
        .and_then(|id| registry?.get(id))
        .and_then(|reg| reg.data::<ReflectComponent>())
    else {
        return format!("<opaque {}B>", info.layout().size());
    };
    let Some(reflected) = reflect_component.reflect(entity_ref) else {
        return format!("<opaque {}B>", info.layout().size());
    };
    reflect::to_json_string(reflected.as_partial_reflect(), redaction).0
}

fn commit_snapshot(
    world: &mut World,
    id: String,
    label: Option<String>,
    data: SnapshotData,
) -> Result<SnapshotSummary, String> {
    if data.byte_size as usize > MAX_TOTAL_BYTES {
        return Err(format!(
            "snapshot size {} exceeds {} byte limit",
            data.byte_size, MAX_TOTAL_BYTES
        ));
    }
    evict_to_fit(world, data.byte_size as usize)?;
    let created_at = CreatedAt::now();
    let final_label = label
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| id.clone());
    let record = SnapshotRecord {
        id: id.clone(),
        label: final_label.clone(),
        entity_count: data.entities.len() as u64,
        resource_count: data.resources.len() as u64,
        byte_size: data.byte_size,
        pinned: false,
        trace_sequence: data.trace_sequence,
    };
    let summary = record.summary(created_at);
    world.spawn((
        Name::new(format!("Snapshot {final_label}")),
        created_at,
        record,
        CapturedSnapshot {
            payload: Arc::new(data),
        },
    ));
    Ok(summary)
}

fn list_snapshots(world: &mut World) -> Vec<SnapshotSummary> {
    let mut query = world.query::<(&SnapshotRecord, &CreatedAt)>();
    let mut rows: Vec<SnapshotSummary> = query
        .iter(world)
        .map(|(record, created_at)| record.summary(*created_at))
        .collect();
    rows.sort_by_key(|right| std::cmp::Reverse(right.created_at_ms));
    rows
}

fn find_payload(world: &mut World, id: &str) -> Option<Arc<SnapshotData>> {
    let mut query = world.query::<(&SnapshotRecord, &CapturedSnapshot)>();
    query
        .iter(world)
        .find(|(record, _)| record.id == id)
        .map(|(_, captured)| Arc::clone(&captured.payload))
}

fn delete_snapshot(world: &mut World, id: &str) -> bool {
    let mut query = world.query::<(Entity, &SnapshotRecord)>();
    let found = query
        .iter(world)
        .find(|(_, record)| record.id == id)
        .map(|(entity, _)| entity);
    if let Some(entity) = found {
        world.despawn(entity);
        return true;
    }
    false
}

fn pin_snapshot(world: &mut World, id: &str, pinned: bool) -> Result<bool, String> {
    let mut query = world.query::<(Entity, &SnapshotRecord)>();
    let mut pinned_count = 0usize;
    let mut target = None;
    for (entity, record) in query.iter(world) {
        if record.pinned {
            pinned_count += 1;
        }
        if record.id == id {
            target = Some((entity, record.pinned));
        }
    }
    let Some((entity, current)) = target else {
        return Ok(false);
    };
    if pinned && !current && pinned_count >= MAX_PINNED {
        return Err(format!("cannot pin more than {MAX_PINNED} snapshots"));
    }
    if let Some(mut record) = world.get_mut::<SnapshotRecord>(entity) {
        record.pinned = pinned;
    }
    Ok(true)
}

fn evict_to_fit(world: &mut World, incoming_bytes: usize) -> Result<(), String> {
    loop {
        let mut query = world.query::<(Entity, &SnapshotRecord, &CreatedAt)>();
        let mut entries: Vec<(Entity, bool, usize, i64)> = query
            .iter(world)
            .map(|(entity, record, created)| {
                (entity, record.pinned, record.byte_size as usize, created.0)
            })
            .collect();
        let total_bytes: usize = entries.iter().map(|entry| entry.2).sum();
        if entries.len() < MAX_SNAPSHOTS
            && total_bytes.saturating_add(incoming_bytes) <= MAX_TOTAL_BYTES
        {
            return Ok(());
        }
        entries.sort_by_key(|entry| entry.3);
        let victim = entries
            .into_iter()
            .find(|entry| !entry.1)
            .map(|entry| entry.0);
        let Some(entity) = victim else {
            return Err("snapshot limit reached and all retained snapshots are pinned".to_string());
        };
        world.despawn(entity);
    }
}
