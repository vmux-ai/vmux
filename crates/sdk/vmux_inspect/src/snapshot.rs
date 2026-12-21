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

use crate::redaction::RedactionRegistry;
use crate::{
    InspectProbeSet, InspectProbeUpdateSet, InspectProjection, InspectSubscription, InspectWatchers,
};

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
                (apply, prepare_diffs)
                    .chain()
                    .in_set(SnapshotApplySet)
                    .in_set(InspectProbeUpdateSet),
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

    if captures.is_empty() && deletes.is_empty() && pins.is_empty() && lists.is_empty() {
        return;
    }

    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();

    for req in captures {
        let raw = RawUuid::new_v4().simple().to_string();
        let id = format!("snap-{}", raw.get(..8).unwrap_or(&raw));
        let data = CaptureSnapshotCommand {
            id: id.clone(),
            redaction: redaction.clone(),
        }
        .apply(world)
        .unwrap();
        let result = CommitSnapshotCommand {
            id,
            label: req.label,
            data,
        }
        .apply(world);
        world.write_message(InspectSnapshotCaptured {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in deletes {
        let deleted = DeleteSnapshotCommand(req.id.clone()).apply(world).unwrap();
        world.write_message(InspectSnapshotDeleted {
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
        world.write_message(InspectSnapshotPinned {
            correlation_id: req.correlation_id,
            result,
        });
    }
    for req in lists {
        let snapshots = ListSnapshotsCommand.apply(world).unwrap();
        world.write_message(InspectSnapshotsListed {
            correlation_id: req.correlation_id,
            snapshots,
        });
    }
}

fn prepare_diffs(world: &mut World) {
    let diffs: Vec<_> = world
        .resource_mut::<bevy_ecs::message::Messages<InspectDiffPrepareRequest>>()
        .drain()
        .collect();
    if diffs.is_empty() {
        return;
    }
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    for req in diffs {
        let result = match FindSnapshotPayloadCommand(req.before_id.clone())
            .apply(world)
            .unwrap()
        {
            None => Err(format!("snapshot not found: {}", req.before_id)),
            Some(before) => {
                let after = if req.live {
                    Ok(Arc::new(
                        CaptureSnapshotCommand {
                            id: "live".to_string(),
                            redaction: redaction.clone(),
                        }
                        .apply(world)
                        .unwrap(),
                    ))
                } else if let Some(ref after_id) = req.after_id {
                    FindSnapshotPayloadCommand(after_id.clone())
                        .apply(world)
                        .unwrap()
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
    let snapshots = ListSnapshotsCommand.apply(world).unwrap();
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
