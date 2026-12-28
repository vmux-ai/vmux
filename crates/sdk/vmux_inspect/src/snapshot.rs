use std::sync::Arc;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid as RawUuid;
use vmux_api::inspect::{SnapshotData, SnapshotSummary};

use capture::CaptureSnapshotCommand;
use store::{
    CommitSnapshotCommand, DeleteSnapshotCommand, FindSnapshotPayloadCommand, ListSnapshotsCommand,
    PinSnapshotCommand,
};

use crate::redaction::RedactionConfig;
use crate::{InspectProbeSet, InspectProbeUpdateSet, Projection, Subscription, Watchers};

mod capture;
mod store;

pub const MAX_SNAPSHOTS: usize = 8;
pub const MAX_PINNED: usize = 2;
pub const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;

pub(crate) struct SnapshotProbePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapshotApplySet;

impl Plugin for SnapshotProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SnapshotCaptureRequest>()
            .add_message::<SnapshotCaptured>()
            .add_message::<SnapshotDeleteRequest>()
            .add_message::<SnapshotDeleted>()
            .add_message::<SnapshotPinRequest>()
            .add_message::<SnapshotPinned>()
            .add_message::<SnapshotsListRequest>()
            .add_message::<SnapshotsListed>()
            .add_message::<DiffPrepareRequest>()
            .add_message::<DiffPrepared>()
            .add_systems(
                Update,
                (apply, prepare_diffs)
                    .chain()
                    .in_set(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
            )
            .add_systems(Last, finish.in_set(InspectProbeSet::Finish));
    }
}

#[derive(Message, Clone)]
pub struct SnapshotCaptureRequest {
    pub correlation_id: u64,
    pub label: Option<String>,
}

#[derive(Message, Clone)]
pub struct SnapshotCaptured {
    pub correlation_id: u64,
    pub result: Result<SnapshotSummary, String>,
}

#[derive(Message, Clone)]
pub struct SnapshotDeleteRequest {
    pub correlation_id: u64,
    pub id: String,
}

#[derive(Message, Clone)]
pub struct SnapshotDeleted {
    pub correlation_id: u64,
    pub id: String,
    pub deleted: bool,
}

#[derive(Message, Clone)]
pub struct SnapshotPinRequest {
    pub correlation_id: u64,
    pub id: String,
    pub pinned: bool,
}

#[derive(Message, Clone)]
pub struct SnapshotPinned {
    pub correlation_id: u64,
    pub result: Result<bool, String>,
}

#[derive(Message, Clone)]
pub struct SnapshotsListRequest {
    pub correlation_id: u64,
}

#[derive(Message, Clone)]
pub struct SnapshotsListed {
    pub correlation_id: u64,
    pub snapshots: Vec<SnapshotSummary>,
}

#[derive(Message, Clone)]
pub struct DiffPrepareRequest {
    pub correlation_id: u64,
    pub before_id: String,
    pub after_id: Option<String>,
    pub live: bool,
}

#[derive(Message, Clone)]
pub struct DiffPrepared {
    pub correlation_id: u64,
    pub result: Result<(Arc<SnapshotData>, Arc<SnapshotData>), String>,
}

fn apply(world: &mut World) {
    let captures: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<SnapshotCaptureRequest>>()
        .drain()
        .collect();
    let deletes: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<SnapshotDeleteRequest>>()
        .drain()
        .collect();
    let pins: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<SnapshotPinRequest>>()
        .drain()
        .collect();
    let lists: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<SnapshotsListRequest>>()
        .drain()
        .collect();

    if captures.is_empty() && deletes.is_empty() && pins.is_empty() && lists.is_empty() {
        return;
    }

    let redaction = world
        .query::<&RedactionConfig>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();

    for req in captures {
        let raw = RawUuid::new_v4().simple().to_string();
        let id = format!("snap-{}", raw.get(..8).unwrap_or(&raw));
        let Ok(data) = CaptureSnapshotCommand {
            id: id.clone(),
            redaction: redaction.clone(),
        }
        .apply(world);
        let result = CommitSnapshotCommand {
            id,
            label: req.label,
            data,
        }
        .apply(world);
        world.write_message(SnapshotCaptured {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in deletes {
        let Ok(deleted) = DeleteSnapshotCommand(req.id.clone()).apply(world);
        world.write_message(SnapshotDeleted {
            correlation_id: req.correlation_id,
            id: req.id,
            deleted,
        });
    }
    for req in pins {
        let result = PinSnapshotCommand {
            id: req.id,
            pinned: req.pinned,
        }
        .apply(world);
        world.write_message(SnapshotPinned {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in lists {
        let Ok(snapshots) = ListSnapshotsCommand.apply(world);
        world.write_message(SnapshotsListed {
            correlation_id: req.correlation_id,
            snapshots,
        });
    }
}

fn prepare_diffs(world: &mut World) {
    let diffs: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<DiffPrepareRequest>>()
        .drain()
        .collect();
    if diffs.is_empty() {
        return;
    }
    let redaction = world
        .query::<&RedactionConfig>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();
    for req in diffs {
        let Ok(before) = FindSnapshotPayloadCommand(req.before_id.clone()).apply(world);
        let result = match before {
            None => Err(format!("snapshot not found: {}", req.before_id)),
            Some(before) => {
                let after = if req.live {
                    let Ok(snapshot) = CaptureSnapshotCommand {
                        id: "live".to_string(),
                        redaction: redaction.clone(),
                    }
                    .apply(world);
                    Ok(Arc::new(snapshot))
                } else if let Some(ref after_id) = req.after_id {
                    let Ok(snapshot) = FindSnapshotPayloadCommand(after_id.clone()).apply(world);
                    snapshot.ok_or_else(|| format!("snapshot not found: {after_id}"))
                } else {
                    Err("select a target snapshot or live world to diff".to_string())
                };
                after.map(|after| (before, after))
            }
        };
        world.write_message(DiffPrepared {
            correlation_id: req.correlation_id,
            result,
        });
    }
}

fn finish(world: &mut World) {
    if !world
        .query::<&Watchers>()
        .iter(world)
        .next()
        .is_some_and(|watchers| watchers.count > 0)
    {
        return;
    }
    let dirty_subs: Vec<Entity> = world
        .query::<(Entity, &Subscription)>()
        .iter(world)
        .filter_map(|(entity, sub)| sub.dirty.then_some(entity))
        .collect();
    if dirty_subs.is_empty() {
        return;
    }
    let Ok(snapshots) = ListSnapshotsCommand.apply(world);
    for entity in dirty_subs {
        if let Some(mut proj) = world.get_mut::<Projection>(entity) {
            proj.snapshots = snapshots.clone();
            proj.revision = proj.revision.wrapping_add(1);
        }
        if let Some(mut sub) = world.get_mut::<Subscription>(entity) {
            sub.dirty = false;
        }
    }
}
