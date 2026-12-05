use std::sync::Arc;

use bevy::prelude::{
    App, Entity, EntityEvent, IntoScheduleConfigs, Message, MessageReader, MessageWriter, On,
    Plugin, Query, Update, World,
};
use bevy_cef::prelude::UiInput;
use vmux_api::inspect::{InspectorEffectKind, SnapshotDiff};
use vmux_ecs::{Operation, OperationTarget};
use vmux_inspect::{RedactionRegistry, SnapshotData, diff, snapshot};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, JobSet};

use super::InspectorSession;
use crate::{
    InspectorSnapshotCaptureRequest, InspectorSnapshotDeleteRequest, InspectorSnapshotDiffRequest,
    InspectorSnapshotPinRequest,
};

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<SnapshotDiffJob>::default())
            .add_message::<CaptureSnapshotCommand>()
            .add_message::<DeleteSnapshotCommand>()
            .add_message::<PinSnapshotCommand>()
            .add_message::<DiffSnapshotCommand>()
            .add_observer(on_snapshot_capture)
            .add_observer(on_snapshot_delete)
            .add_observer(on_snapshot_pin)
            .add_observer(on_snapshot_diff)
            .add_systems(
                Update,
                (
                    apply_capture_commands,
                    apply_delete_commands,
                    apply_pin_commands,
                    apply_diff_commands,
                )
                    .chain()
                    .after(bevy_cef::prelude::UiEventSystems::Flush),
            )
            .add_systems(Update, collect_diff_jobs.in_set(JobSet::Apply));
    }
}

#[derive(Clone)]
struct SnapshotDiffJob {
    before: Arc<SnapshotData>,
    after: Arc<SnapshotData>,
}

impl Job for SnapshotDiffJob {
    type Output = SnapshotDiff;

    fn run(self) -> Self::Output {
        diff::compute(&self.before, &self.after)
    }
}

#[derive(Message, Clone)]
struct CaptureSnapshotCommand {
    page: Entity,
    label: String,
}

#[derive(Message, Clone)]
struct DeleteSnapshotCommand {
    page: Entity,
    id: String,
}

#[derive(Message, Clone)]
struct PinSnapshotCommand {
    page: Entity,
    id: String,
    pinned: bool,
}

#[derive(Message, Clone)]
struct DiffSnapshotCommand {
    page: Entity,
    before_id: String,
    after_id: Option<String>,
    live: bool,
}

fn on_snapshot_capture(
    event: On<UiInput<InspectorSnapshotCaptureRequest>>,
    mut writer: MessageWriter<CaptureSnapshotCommand>,
) {
    writer.write(CaptureSnapshotCommand {
        page: event.event_target(),
        label: event.payload.label.clone(),
    });
}

fn on_snapshot_delete(
    event: On<UiInput<InspectorSnapshotDeleteRequest>>,
    mut writer: MessageWriter<DeleteSnapshotCommand>,
) {
    writer.write(DeleteSnapshotCommand {
        page: event.event_target(),
        id: event.payload.id.clone(),
    });
}

fn on_snapshot_pin(
    event: On<UiInput<InspectorSnapshotPinRequest>>,
    mut writer: MessageWriter<PinSnapshotCommand>,
) {
    writer.write(PinSnapshotCommand {
        page: event.event_target(),
        id: event.payload.id.clone(),
        pinned: event.payload.pinned,
    });
}

fn on_snapshot_diff(
    event: On<UiInput<InspectorSnapshotDiffRequest>>,
    mut writer: MessageWriter<DiffSnapshotCommand>,
) {
    writer.write(DiffSnapshotCommand {
        page: event.event_target(),
        before_id: event.payload.before_id.clone(),
        after_id: event.payload.after_id.clone(),
        live: event.payload.live,
    });
}

fn apply_capture_commands(world: &mut World) {
    let pending: Vec<CaptureSnapshotCommand> = world
        .resource_mut::<bevy::ecs::message::Messages<CaptureSnapshotCommand>>()
        .drain()
        .collect();
    for command in pending {
        let result = snapshot::capture_into_world(world, Some(command.label));
        if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
            match result {
                Ok(summary) => {
                    if session.compare_before.is_none() {
                        session.compare_before = Some(summary.id.clone());
                    } else {
                        session.compare_after = Some(summary.id.clone());
                        session.compare_live = false;
                    }
                    session.status_error = None;
                    session.set_effect(InspectorEffectKind::CapturedSnapshot, summary.id);
                }
                Err(error) => {
                    session.status_error = Some(error.clone());
                    session.set_effect(InspectorEffectKind::Error, error);
                }
            }
        }
    }
}

fn apply_delete_commands(world: &mut World) {
    let pending: Vec<DeleteSnapshotCommand> = world
        .resource_mut::<bevy::ecs::message::Messages<DeleteSnapshotCommand>>()
        .drain()
        .collect();
    for command in pending {
        snapshot::delete(world, &command.id);
        if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
            if session.compare_before.as_deref() == Some(&command.id) {
                session.compare_before = None;
            }
            if session.compare_after.as_deref() == Some(&command.id) {
                session.compare_after = None;
            }
            session.dirty = true;
        }
    }
}

fn apply_pin_commands(world: &mut World) {
    let pending: Vec<PinSnapshotCommand> = world
        .resource_mut::<bevy::ecs::message::Messages<PinSnapshotCommand>>()
        .drain()
        .collect();
    for command in pending {
        let result = snapshot::set_pinned(world, &command.id, command.pinned);
        if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
            if let Err(error) = result {
                session.status_error = Some(error.clone());
                session.set_effect(InspectorEffectKind::Error, error);
            } else {
                session.status_error = None;
                session.dirty = true;
            }
        }
    }
}

fn apply_diff_commands(world: &mut World) {
    let pending: Vec<DiffSnapshotCommand> = world
        .resource_mut::<bevy::ecs::message::Messages<DiffSnapshotCommand>>()
        .drain()
        .collect();
    for command in pending {
        let Some(before) = snapshot::find_payload(world, &command.before_id) else {
            if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
                session.status_error = Some(format!("snapshot not found: {}", command.before_id));
                session.dirty = true;
            }
            continue;
        };
        let after = if command.live {
            let redaction = world
                .get_resource::<RedactionRegistry>()
                .cloned()
                .unwrap_or_default();
            Some(Arc::new(snapshot::capture_data(
                world,
                "live".to_string(),
                &redaction,
            )))
        } else if let Some(ref id) = command.after_id {
            snapshot::find_payload(world, id)
        } else {
            None
        };
        let Some(after) = after else {
            if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
                session.status_error =
                    Some("select a target snapshot or live world to diff".into());
                session.dirty = true;
            }
            continue;
        };
        if let Some(mut session) = world.get_mut::<InspectorSession>(command.page) {
            session.compare_before = Some(command.before_id);
            session.compare_after = command.after_id;
            session.compare_live = command.live;
            session.diff_pending = true;
            session.status_error = None;
            session.dirty = true;
        }
        if let Ok(bundle) = Operation::bundle("inspector.diff") {
            world.spawn((
                bundle,
                OperationTarget::new(command.page),
                JobRequest(SnapshotDiffJob { before, after }),
            ));
        }
    }
}

fn collect_diff_jobs(
    mut ready: MessageReader<JobReady<SnapshotDiffJob>>,
    jobs: Query<(&OperationTarget, &JobResult<SnapshotDiffJob>)>,
    mut sessions: Query<&mut InspectorSession>,
) {
    for event in ready.read() {
        let Ok((target, result)) = jobs.get(event.entity) else {
            continue;
        };
        let Ok(mut session) = sessions.get_mut(target.entity()) else {
            continue;
        };
        session.diff_pending = false;
        match &result.0 {
            Ok(diff) => {
                session.diff = Some(diff.clone());
                session.status_error = None;
            }
            Err(error) => {
                session.status_error = Some(error.clone());
            }
        }
        session.dirty = true;
    }
}
