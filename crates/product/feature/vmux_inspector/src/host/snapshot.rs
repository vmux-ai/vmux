use std::sync::Arc;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageReader, MessageWriter,
    On, Query, ResMut, With,
};
use vmux_api::inspect::{InspectorEffectKind, SnapshotData, SnapshotDiff};
use vmux_ecs::{Operation, OperationTarget, UiEvent};
use vmux_inspect::{
    InspectDiffPrepareRequest, InspectDiffPrepared, InspectProbeUpdateSet,
    InspectSnapshotCaptureRequest, InspectSnapshotCaptured, InspectSnapshotDeleteRequest,
    InspectSnapshotDeleted, InspectSnapshotPinRequest, InspectSnapshotPinned, diff,
};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, JobSet};

use super::service_bridge::RuntimeScope;
use super::session::InspectorSessions;
use super::{InspectCorrelationSeq, InspectorSession};
use crate::{
    InspectorSnapshotCaptureRequest as UiSnapshotCaptureRequest,
    InspectorSnapshotDeleteRequest as UiSnapshotDeleteRequest,
    InspectorSnapshotDiffRequest as UiSnapshotDiffRequest,
    InspectorSnapshotPinRequest as UiSnapshotPinRequest,
};

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InspectCorrelationSeq>()
            .add_plugins(JobPlugin::<SnapshotDiffJob>::default())
            .add_observer(on_capture)
            .add_observer(on_delete)
            .add_observer(on_pin)
            .add_observer(on_diff)
            .add_systems(
                Update,
                (
                    collect_captures,
                    collect_deletes,
                    collect_pins,
                    collect_prepared_diffs,
                )
                    .after(InspectProbeUpdateSet)
                    .after(JobSet::Apply),
            )
            .add_systems(Update, collect_diff_jobs.in_set(JobSet::Apply));
    }
}

#[derive(Component)]
struct PendingPageCapture;

#[derive(Component)]
struct PendingPageDelete;

#[derive(Component)]
struct PendingPagePin;

#[derive(Component)]
struct PendingPageSnapshot {
    correlation_id: u64,
    page: Entity,
}

#[derive(Component)]
struct PendingPageDiff {
    correlation_id: u64,
    page: Entity,
    runtime_generation: u64,
    diff_generation: u64,
    before_id: String,
    after_id: Option<String>,
    live: bool,
}

#[derive(Component, Clone, Copy)]
struct DiffRuntimeGeneration {
    runtime_generation: u64,
    diff_generation: u64,
}

#[derive(Clone)]
struct SnapshotDiffJob {
    before: Arc<SnapshotData>,
    after: Arc<SnapshotData>,
}

impl Job for SnapshotDiffJob {
    type Output = SnapshotDiff;

    fn run(self) -> Self::Output {
        diff::SnapshotDiffer {
            before: &self.before,
            after: &self.after,
        }
        .compute()
    }
}

fn on_capture(
    event: On<UiEvent<UiSnapshotCaptureRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<InspectSnapshotCaptureRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && scope.is_external(&session)
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        InspectorSessions::set_effect(&mut session, InspectorEffectKind::Error, message);
        return;
    }
    seq.0 = seq.0.wrapping_add(1);
    let correlation_id = seq.0;
    commands.spawn((
        PendingPageCapture,
        PendingPageSnapshot {
            correlation_id,
            page,
        },
    ));
    writer.write(InspectSnapshotCaptureRequest {
        correlation_id,
        label: Some(event.payload.label.clone()),
    });
}

fn on_delete(
    event: On<UiEvent<UiSnapshotDeleteRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<InspectSnapshotDeleteRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && scope.is_external(&session)
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        InspectorSessions::set_effect(&mut session, InspectorEffectKind::Error, message);
        return;
    }
    seq.0 = seq.0.wrapping_add(1);
    let correlation_id = seq.0;
    commands.spawn((
        PendingPageDelete,
        PendingPageSnapshot {
            correlation_id,
            page,
        },
    ));
    writer.write(InspectSnapshotDeleteRequest {
        correlation_id,
        id: event.payload.id.clone(),
    });
}

fn on_pin(
    event: On<UiEvent<UiSnapshotPinRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<InspectSnapshotPinRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && scope.is_external(&session)
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        InspectorSessions::set_effect(&mut session, InspectorEffectKind::Error, message);
        return;
    }
    seq.0 = seq.0.wrapping_add(1);
    let correlation_id = seq.0;
    commands.spawn((
        PendingPagePin,
        PendingPageSnapshot {
            correlation_id,
            page,
        },
    ));
    writer.write(InspectSnapshotPinRequest {
        correlation_id,
        id: event.payload.id.clone(),
        pinned: event.payload.pinned,
    });
}

fn on_diff(
    event: On<UiEvent<UiSnapshotDiffRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<InspectDiffPrepareRequest>,
) {
    let page = event.event_target();
    let mut runtime_generation = 0;
    let mut diff_generation = 0;
    if let Ok(mut session) = sessions.get_mut(page) {
        if scope.is_external(&session) {
            let message = "Snapshots are only supported for the local runtime";
            session.status_error = Some(message.to_string());
            InspectorSessions::set_effect(&mut session, InspectorEffectKind::Error, message);
            return;
        }
        runtime_generation = session.runtime_generation;
        session.diff_generation = session.diff_generation.wrapping_add(1).max(1);
        diff_generation = session.diff_generation;
    }
    seq.0 = seq.0.wrapping_add(1);
    let correlation_id = seq.0;
    commands.spawn(PendingPageDiff {
        correlation_id,
        page,
        runtime_generation,
        diff_generation,
        before_id: event.payload.before_id.clone(),
        after_id: event.payload.after_id.clone(),
        live: event.payload.live,
    });
    writer.write(InspectDiffPrepareRequest {
        correlation_id,
        before_id: event.payload.before_id.clone(),
        after_id: event.payload.after_id.clone(),
        live: event.payload.live,
    });
}

fn collect_captures(
    mut captured: MessageReader<InspectSnapshotCaptured>,
    pending: Query<(Entity, &PendingPageSnapshot), With<PendingPageCapture>>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in captured.read() {
        let Some((pending_entity, page)) = pending
            .iter()
            .find(|(_, item)| item.correlation_id == event.correlation_id)
            .map(|(entity, item)| (entity, item.page))
        else {
            continue;
        };
        commands.entity(pending_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        match &event.result {
            Ok(summary) => {
                if session.compare_before.is_none() {
                    session.compare_before = Some(summary.id.clone());
                } else {
                    session.compare_after = Some(summary.id.clone());
                    session.compare_live = false;
                }
                session.status_error = None;
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::CapturedSnapshot,
                    summary.id.clone(),
                );
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                InspectorSessions::set_effect(
                    &mut session,
                    InspectorEffectKind::Error,
                    error.clone(),
                );
            }
        }
    }
}

fn collect_deletes(
    mut deleted: MessageReader<InspectSnapshotDeleted>,
    pending: Query<(Entity, &PendingPageSnapshot), With<PendingPageDelete>>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in deleted.read() {
        let Some((pending_entity, page)) = pending
            .iter()
            .find(|(_, item)| item.correlation_id == event.correlation_id)
            .map(|(entity, item)| (entity, item.page))
        else {
            continue;
        };
        commands.entity(pending_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if session.compare_before.as_deref() == Some(event.id.as_str()) {
            session.compare_before = None;
        }
        if session.compare_after.as_deref() == Some(event.id.as_str()) {
            session.compare_after = None;
        }
        session.dirty = true;
    }
}

fn collect_pins(
    mut pinned: MessageReader<InspectSnapshotPinned>,
    pending: Query<(Entity, &PendingPageSnapshot), With<PendingPagePin>>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in pinned.read() {
        let Some((pending_entity, page)) = pending
            .iter()
            .find(|(_, item)| item.correlation_id == event.correlation_id)
            .map(|(entity, item)| (entity, item.page))
        else {
            continue;
        };
        commands.entity(pending_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if let Err(error) = &event.result {
            session.status_error = Some(error.clone());
            InspectorSessions::set_effect(&mut session, InspectorEffectKind::Error, error.clone());
        } else {
            session.status_error = None;
            session.dirty = true;
        }
    }
}

fn collect_prepared_diffs(
    mut prepared: MessageReader<InspectDiffPrepared>,
    pending: Query<(Entity, &PendingPageDiff)>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in prepared.read() {
        let Some((pending_entity, item)) = pending
            .iter()
            .find(|(_, item)| item.correlation_id == event.correlation_id)
        else {
            continue;
        };
        let page = item.page;
        let runtime_generation = item.runtime_generation;
        let diff_generation = item.diff_generation;
        let before_id = item.before_id.clone();
        let after_id = item.after_id.clone();
        let live = item.live;
        commands.entity(pending_entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        if session.runtime_generation != runtime_generation
            || session.diff_generation != diff_generation
        {
            continue;
        }
        match &event.result {
            Ok((before, after)) => {
                session.compare_before = Some(before_id);
                session.compare_after = after_id;
                session.compare_live = live;
                session.diff_pending = true;
                session.status_error = None;
                session.dirty = true;
                if let Ok(bundle) = Operation::bundle("inspector.diff") {
                    commands.spawn((
                        bundle,
                        OperationTarget::new(page),
                        DiffRuntimeGeneration {
                            runtime_generation,
                            diff_generation,
                        },
                        JobRequest(SnapshotDiffJob {
                            before: Arc::clone(before),
                            after: Arc::clone(after),
                        }),
                    ));
                }
            }
            Err(error) => {
                session.diff_pending = false;
                session.status_error = Some(error.clone());
                session.dirty = true;
            }
        }
    }
}

fn collect_diff_jobs(
    mut ready: MessageReader<JobReady<SnapshotDiffJob>>,
    jobs: Query<(
        &OperationTarget,
        &DiffRuntimeGeneration,
        &JobResult<SnapshotDiffJob>,
    )>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok((target, generation, result)) = jobs.get(event.entity) else {
            commands.entity(event.entity).try_despawn();
            continue;
        };
        commands.entity(event.entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(target.entity()) else {
            continue;
        };
        if session.runtime_generation != generation.runtime_generation
            || session.diff_generation != generation.diff_generation
        {
            continue;
        }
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
