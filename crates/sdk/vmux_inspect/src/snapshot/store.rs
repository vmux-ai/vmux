use std::cmp::Reverse;
use std::convert::Infallible;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use vmux_api::inspect::{SnapshotData, SnapshotSummary};
use vmux_ecs::CreatedAt;

use super::{MAX_PINNED, MAX_SNAPSHOTS, MAX_TOTAL_BYTES};
use crate::{CapturedSnapshot, SnapshotRecord};

struct SnapshotRow(SnapshotSummary);

impl From<(&SnapshotRecord, CreatedAt)> for SnapshotRow {
    fn from((record, created_at): (&SnapshotRecord, CreatedAt)) -> Self {
        Self(SnapshotSummary {
            id: record.id.clone(),
            label: record.label.clone(),
            created_at_ms: created_at.0,
            entity_count: record.entity_count,
            resource_count: record.resource_count,
            byte_size: record.byte_size,
            pinned: record.pinned,
            trace_sequence: record.trace_sequence,
        })
    }
}

pub(super) struct CommitSnapshotCommand {
    pub(super) id: String,
    pub(super) label: Option<String>,
    pub(super) data: SnapshotData,
}

impl Command for CommitSnapshotCommand {
    type Out = Result<SnapshotSummary, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let incoming = self.data.byte_size as usize;
        if incoming > MAX_TOTAL_BYTES {
            return Err(format!(
                "snapshot size {} exceeds {MAX_TOTAL_BYTES} byte limit",
                self.data.byte_size
            ));
        }
        EvictSnapshotsCommand(incoming).apply(world)?;
        let created_at = CreatedAt(vmux_ecs::UnixMillis::now().0);
        let final_label = self
            .label
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| self.id.clone());
        let record = SnapshotRecord {
            id: self.id,
            label: final_label.clone(),
            entity_count: self.data.entities.len() as u64,
            resource_count: self.data.resources.len() as u64,
            byte_size: self.data.byte_size,
            pinned: false,
            trace_sequence: self.data.trace_sequence,
        };
        let summary = SnapshotRow::from((&record, created_at)).0;
        world.spawn((
            Name::new(format!("Snapshot {final_label}")),
            created_at,
            record,
            CapturedSnapshot {
                payload: Arc::new(self.data),
            },
        ));
        Ok(summary)
    }
}

struct EvictSnapshotsCommand(usize);

impl Command for EvictSnapshotsCommand {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let incoming = self.0;
        let mut entries: Vec<_> = world
            .query::<(Entity, &SnapshotRecord, &CreatedAt)>()
            .iter(world)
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
                world.despawn(entity);
                count -= 1;
                bytes = bytes.saturating_sub(size);
            }
        }
        Ok(())
    }
}

pub(super) struct ListSnapshotsCommand;

impl Command for ListSnapshotsCommand {
    type Out = Result<Vec<SnapshotSummary>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut rows: Vec<SnapshotSummary> = world
            .query::<(&SnapshotRecord, &CreatedAt)>()
            .iter(world)
            .map(|(r, c)| SnapshotRow::from((r, *c)).0)
            .collect();
        rows.sort_by_key(|r| Reverse(r.created_at_ms));
        Ok(rows)
    }
}

pub(super) struct FindSnapshotPayloadCommand(pub(super) String);

impl Command for FindSnapshotPayloadCommand {
    type Out = Result<Option<Arc<SnapshotData>>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        Ok(world
            .query::<(&SnapshotRecord, &CapturedSnapshot)>()
            .iter(world)
            .find(|(r, _)| r.id == self.0)
            .map(|(_, c)| Arc::clone(&c.payload)))
    }
}

pub(super) struct DeleteSnapshotCommand(pub(super) String);

impl Command for DeleteSnapshotCommand {
    type Out = Result<bool, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let found = world
            .query::<(Entity, &SnapshotRecord)>()
            .iter(world)
            .find_map(|(e, r)| (r.id == self.0).then_some(e));
        Ok(found.is_some_and(|e| {
            world.despawn(e);
            true
        }))
    }
}

pub(super) struct PinSnapshotCommand {
    pub(super) id: String,
    pub(super) pinned: bool,
}

impl Command for PinSnapshotCommand {
    type Out = Result<bool, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let mut query = world.query::<(Entity, &SnapshotRecord)>();
        let (mut pinned_count, mut target) = (0usize, None);
        for (entity, record) in query.iter(world) {
            pinned_count += usize::from(record.pinned);
            if record.id == self.id {
                target = Some((entity, record.pinned));
            }
        }
        let Some((entity, current)) = target else {
            return Ok(false);
        };
        if self.pinned && !current && pinned_count >= MAX_PINNED {
            return Err(format!("cannot pin more than {MAX_PINNED} snapshots"));
        }
        if let Some(mut record) = world.get_mut::<SnapshotRecord>(entity) {
            record.pinned = self.pinned;
        }
        Ok(true)
    }
}
