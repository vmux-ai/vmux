use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bevy_ecs::observer::Observer;
use bevy_ecs::prelude::*;
use uuid::Uuid as RawUuid;
use vmux_api::inspect::{EntitySummaryRow, SnapshotSummary};
use vmux_ecs::{CreatedAt, Uuid};

use crate::detail;
use crate::redaction::RedactionRegistry;
use crate::{CapturedSnapshot, SnapshotRecord};

pub const MAX_SNAPSHOTS: usize = 8;
pub const MAX_PINNED: usize = 2;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const MAX_CAPTURED_ENTITIES: usize = 2000;

#[derive(Clone, Debug)]
pub struct SnapshotEntityData {
    pub key: String,
    pub entity: u64,
    pub name: String,
    pub components: BTreeMap<String, String>,
    pub summary: EntitySummaryRow,
}

#[derive(Clone, Debug)]
pub struct SnapshotData {
    pub id: String,
    pub entities: BTreeMap<String, SnapshotEntityData>,
    pub resources: BTreeMap<String, String>,
    pub byte_size: usize,
}

pub fn capture_data(world: &World, id: String, redaction: &RedactionRegistry) -> SnapshotData {
    let mut entities = BTreeMap::new();
    let mut resources = BTreeMap::new();
    let mut byte_size: usize = 0;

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
            if let Some((item, size)) = capture_entity(world, entity, redaction) {
                byte_size += size;
                entities.insert(item.key.clone(), item);
            }
        }
    }

    for (comp_id, _) in world.resource_entities().iter() {
        let Some(info) = world.components().get_info(comp_id) else {
            continue;
        };
        let name = info.name().to_string();
        let Some(res) = detail::read_resource(world, &name, redaction) else {
            continue;
        };
        let value = if res.value_json.is_empty() {
            format!("<opaque {}B>", res.size_bytes)
        } else {
            res.value_json
        };
        byte_size += name.len() + value.len();
        resources.insert(name, value);
    }

    SnapshotData {
        id,
        entities,
        resources,
        byte_size,
    }
}

fn capture_entity(
    world: &World,
    entity: Entity,
    redaction: &RedactionRegistry,
) -> Option<(SnapshotEntityData, usize)> {
    let entity_ref = world.get_entity(entity).ok()?;
    if entity_ref.contains::<SnapshotRecord>() {
        return None;
    }
    let detail = detail::read_entity(world, entity, redaction)?;
    let key = entity_ref
        .get::<Uuid>()
        .map(|uuid| format!("uuid:{}", uuid.0))
        .unwrap_or_else(|| format!("entity:{}", entity.to_bits()));
    let mut components = BTreeMap::new();
    let mut short_names = Vec::new();
    let mut size = key.len() + detail.name.len();
    for row in &detail.components {
        let value = if row.value_json.is_empty() {
            format!("<opaque {}B>", row.size_bytes)
        } else {
            row.value_json.clone()
        };
        size += row.name.len() + value.len();
        components.insert(row.name.clone(), value);
        if short_names.len() < 8 {
            short_names.push(row.short_name.clone());
        }
    }
    let parent = entity_ref.get::<ChildOf>().map(|p| p.parent().to_bits());
    let child_count = entity_ref
        .get::<Children>()
        .map(|c| c.len() as u32)
        .unwrap_or(0);
    let summary = EntitySummaryRow {
        entity: entity.to_bits(),
        name: detail.name.clone(),
        component_count: detail.components.len() as u32,
        components: short_names,
        parent,
        child_count,
    };
    Some((
        SnapshotEntityData {
            key,
            entity: entity.to_bits(),
            name: detail.name,
            components,
            summary,
        },
        size,
    ))
}

pub fn capture_into_world(
    world: &mut World,
    label: Option<String>,
) -> Result<SnapshotSummary, String> {
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let id = format!("snap-{}", &RawUuid::new_v4().simple().to_string()[..8]);
    let data = capture_data(world, id.clone(), &redaction);
    if data.byte_size > MAX_TOTAL_BYTES {
        return Err(format!(
            "snapshot size {} exceeds {} byte limit",
            data.byte_size, MAX_TOTAL_BYTES
        ));
    }

    evict_to_fit(world, data.byte_size)?;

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
        byte_size: data.byte_size as u64,
        pinned: false,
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

pub fn list(world: &mut World) -> Vec<SnapshotSummary> {
    let mut query = world.query::<(&SnapshotRecord, &CreatedAt)>();
    let mut rows: Vec<SnapshotSummary> = query
        .iter(world)
        .map(|(record, created_at)| record.summary(*created_at))
        .collect();
    rows.sort_by_key(|right| std::cmp::Reverse(right.created_at_ms));
    rows
}

pub fn find_payload(world: &mut World, id: &str) -> Option<Arc<SnapshotData>> {
    let mut query = world.query::<(&SnapshotRecord, &CapturedSnapshot)>();
    query
        .iter(world)
        .find(|(record, _)| record.id == id)
        .map(|(_, captured)| Arc::clone(&captured.payload))
}

pub fn delete(world: &mut World, id: &str) -> bool {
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

pub fn set_pinned(world: &mut World, id: &str, pinned: bool) -> Result<bool, String> {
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
