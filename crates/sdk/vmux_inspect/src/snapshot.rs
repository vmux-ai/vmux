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

use crate::detail::TypeName;
use crate::redaction::{RedactionPolicy, RedactionRegistry};
use crate::reflect;
use crate::{
    CapturedSnapshot, InspectProbeSet, InspectProbeUpdateSet, InspectProjection,
    InspectSubscription, InspectWatchers, SnapshotRecord, SnapshotRecordView,
};

pub const MAX_SNAPSHOTS: usize = 8;
pub const MAX_PINNED: usize = 2;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const MAX_CAPTURED_ENTITIES: usize = 2000;

pub(crate) struct SnapshotProbePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapshotApplySet;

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
            .add_systems(
                Update,
                apply.in_set(SnapshotApplySet).in_set(InspectProbeUpdateSet),
            )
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
    let captures: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotCaptureRequest>>()
        .drain()
        .collect();
    let deletes: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotDeleteRequest>>()
        .drain()
        .collect();
    let pins: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotPinRequest>>()
        .drain()
        .collect();
    let lists: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectSnapshotsListRequest>>()
        .drain()
        .collect();
    let diffs: Vec<_> = world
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
        let raw = RawUuid::new_v4().simple().to_string();
        let id = format!("snap-{}", raw.get(..8).unwrap_or(&raw));
        let data = SnapshotCapture {
            world,
            redaction: &redaction,
        }
        .capture(id.clone());
        let result = SnapshotCommit(world).commit(id, req.label, data);
        world.write_message(InspectSnapshotCaptured {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in deletes {
        let deleted = SnapshotStore(world).delete(&req.id);
        world.write_message(InspectSnapshotDeleted {
            correlation_id: req.correlation_id,
            id: req.id,
            deleted,
        });
    }
    for req in pins {
        let result = SnapshotStore(world).pin(&req.id, req.pinned);
        world.write_message(InspectSnapshotPinned {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in lists {
        let snapshots = SnapshotStore(world).list();
        world.write_message(InspectSnapshotsListed {
            correlation_id: req.correlation_id,
            snapshots,
        });
    }
    for req in diffs {
        let result = match SnapshotStore(world).find_payload(&req.before_id) {
            None => Err(format!("snapshot not found: {}", req.before_id)),
            Some(before) => {
                let after = if req.live {
                    Ok(Arc::new(
                        SnapshotCapture {
                            world,
                            redaction: &redaction,
                        }
                        .capture("live".to_string()),
                    ))
                } else if let Some(ref after_id) = req.after_id {
                    SnapshotStore(world)
                        .find_payload(after_id)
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
        .is_some_and(|watchers| watchers.count > 0)
    {
        return;
    }
    let dirty_subs: Vec<Entity> = world
        .query::<(Entity, &InspectSubscription)>()
        .iter(world)
        .filter_map(|(entity, sub)| sub.dirty.then_some(entity))
        .collect();
    if dirty_subs.is_empty() {
        return;
    }
    let snapshots = SnapshotStore(world).list();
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

struct SnapshotCapture<'a> {
    world: &'a World,
    redaction: &'a RedactionRegistry,
}

impl SnapshotCapture<'_> {
    fn capture(self, id: String) -> SnapshotData {
        let registry = self.world.get_resource::<AppTypeRegistry>().cloned();
        let guard = registry.as_ref().map(|reg| reg.read());
        let entity_capture = SnapshotEntityCapture {
            world: self.world,
            registry: guard.as_deref(),
            redaction: self.redaction,
        };
        let mut entities = Vec::new();
        let mut resources = Vec::new();
        let mut byte_size: u64 = 0;

        let resource_entities: HashSet<Entity> = self
            .world
            .resource_entities()
            .iter()
            .map(|(_, entity)| entity)
            .collect();
        let observer_id = self.world.components().component_id::<Observer>();

        for archetype in self.world.archetypes().iter() {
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
                if let Some((item, size)) = entity_capture.capture(entity) {
                    byte_size += size;
                    entities.push(item);
                }
            }
        }

        for (comp_id, entity) in self.world.resource_entities().iter() {
            let Some(info) = self.world.components().get_info(comp_id) else {
                continue;
            };
            let Ok(entity_ref) = self.world.get_entity(entity) else {
                continue;
            };
            let name = info.name().to_string();
            let value = entity_capture.encode_value(entity_ref, info);
            byte_size += (name.len() + value.len()) as u64;
            resources.push(SnapshotResourceEntry {
                name,
                value_json: value,
            });
        }

        let trace_sequence = self
            .world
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
}

struct SnapshotEntityCapture<'a> {
    world: &'a World,
    registry: Option<&'a bevy_reflect::TypeRegistry>,
    redaction: &'a RedactionRegistry,
}

impl SnapshotEntityCapture<'_> {
    fn capture(&self, entity: Entity) -> Option<(SnapshotEntityEntry, u64)> {
        let entity_ref = self.world.get_entity(entity).ok()?;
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
            let Some(info) = self.world.components().get_info(comp_id) else {
                continue;
            };
            let full_name = info.name().to_string();
            let short = TypeName(&full_name).short();
            let value = self.encode_value(entity_ref, info);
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
        &self,
        entity_ref: EntityRef<'_>,
        info: &bevy_ecs::component::ComponentInfo,
    ) -> String {
        let full_name = info.name().to_string();
        if RedactionPolicy(self.redaction).is_type_redacted(info.type_id(), &full_name) {
            return RedactionPolicy::redacted_type_placeholder(&full_name);
        }
        let Some(reflect_component) = info
            .type_id()
            .and_then(|id| self.registry?.get(id))
            .and_then(|reg| reg.data::<ReflectComponent>())
        else {
            return format!("<opaque {}B>", info.layout().size());
        };
        let Some(reflected) = reflect_component.reflect(entity_ref) else {
            return format!("<opaque {}B>", info.layout().size());
        };
        reflect::ReflectEncoder::new(self.redaction)
            .encode_json(reflected.as_partial_reflect())
            .0
    }
}

struct SnapshotCommit<'a>(&'a mut World);

impl SnapshotCommit<'_> {
    fn commit(
        mut self,
        id: String,
        label: Option<String>,
        data: SnapshotData,
    ) -> Result<SnapshotSummary, String> {
        if data.byte_size as usize > MAX_TOTAL_BYTES {
            return Err(format!(
                "snapshot size {} exceeds {MAX_TOTAL_BYTES} byte limit",
                data.byte_size
            ));
        }
        self.evict_to_fit(data.byte_size as usize)?;
        let created_at = CreatedAt::now();
        let final_label = label
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| id.clone());
        let record = SnapshotRecord {
            id,
            label: final_label.clone(),
            entity_count: data.entities.len() as u64,
            resource_count: data.resources.len() as u64,
            byte_size: data.byte_size,
            pinned: false,
            trace_sequence: data.trace_sequence,
        };
        let summary = SnapshotRecordView(&record).summary(created_at);
        self.0.spawn((
            Name::new(format!("Snapshot {final_label}")),
            created_at,
            record,
            CapturedSnapshot {
                payload: Arc::new(data),
            },
        ));
        Ok(summary)
    }

    fn evict_to_fit(&mut self, incoming: usize) -> Result<(), String> {
        let mut entries: Vec<_> = self
            .0
            .query::<(Entity, &SnapshotRecord, &CreatedAt)>()
            .iter(self.0)
            .map(|(e, r, c)| (e, r.pinned, r.byte_size as usize, c.0))
            .collect();
        let (pinned_count, pinned_bytes) = entries.iter().fold((0usize, 0usize), |(c, b), e| {
            if e.1 { (c + 1, b + e.2) } else { (c, b) }
        });
        if pinned_count >= MAX_SNAPSHOTS || pinned_bytes.saturating_add(incoming) > MAX_TOTAL_BYTES
        {
            return Err("snapshot limit reached and all retained snapshots are pinned".into());
        }
        let (mut count, mut bytes) = (entries.len(), entries.iter().map(|e| e.2).sum::<usize>());
        entries.sort_by_key(|e| e.3);
        for (entity, pinned, size, _) in entries {
            if count < MAX_SNAPSHOTS && bytes.saturating_add(incoming) <= MAX_TOTAL_BYTES {
                break;
            }
            if !pinned {
                self.0.despawn(entity);
                count -= 1;
                bytes = bytes.saturating_sub(size);
            }
        }
        Ok(())
    }
}

struct SnapshotStore<'a>(&'a mut World);

impl SnapshotStore<'_> {
    fn list(&mut self) -> Vec<SnapshotSummary> {
        let mut rows: Vec<SnapshotSummary> = self
            .0
            .query::<(&SnapshotRecord, &CreatedAt)>()
            .iter(self.0)
            .map(|(r, c)| SnapshotRecordView(r).summary(*c))
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.created_at_ms));
        rows
    }

    fn find_payload(&mut self, id: &str) -> Option<Arc<SnapshotData>> {
        self.0
            .query::<(&SnapshotRecord, &CapturedSnapshot)>()
            .iter(self.0)
            .find(|(r, _)| r.id == id)
            .map(|(_, c)| Arc::clone(&c.payload))
    }

    fn delete(&mut self, id: &str) -> bool {
        let found = self
            .0
            .query::<(Entity, &SnapshotRecord)>()
            .iter(self.0)
            .find_map(|(e, r)| (r.id == id).then_some(e));
        found.is_some_and(|e| {
            self.0.despawn(e);
            true
        })
    }

    fn pin(&mut self, id: &str, pinned: bool) -> Result<bool, String> {
        let mut query = self.0.query::<(Entity, &SnapshotRecord)>();
        let (mut pinned_count, mut target) = (0usize, None);
        for (entity, record) in query.iter(self.0) {
            pinned_count += usize::from(record.pinned);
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
        if let Some(mut record) = self.0.get_mut::<SnapshotRecord>(entity) {
            record.pinned = pinned;
        }
        Ok(true)
    }
}
