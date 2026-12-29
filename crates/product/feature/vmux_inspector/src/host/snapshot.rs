use std::sync::Arc;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageWriter, On, Or,
    Populated, PopulatedMessageReader, Query, ResMut, With, Without,
};
use bevy_ecs::world::DeferredWorld;
use vmux_api::inspect::{InspectorEffect, InspectorEffectKind, SnapshotData, SnapshotDiff};
use vmux_ecs::{JobWake, Operation, OperationBundle, OperationState, OperationTarget, UiEvent};
use vmux_inspect::{
    DiffPrepareRequest, DiffPrepared, InspectProbeUpdateSet, SnapshotCaptureRequest,
    SnapshotCaptured, SnapshotDeleteRequest, SnapshotDeleted, SnapshotPinRequest, SnapshotPinned,
    diff,
};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};

use super::socket_bridge::RuntimeTarget;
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
            .add_plugins(BlockingTaskPlugin::<SnapshotDiffOutcome>::default())
            .add_observer(on_capture)
            .add_observer(on_delete)
            .add_observer(on_pin)
            .add_observer(on_diff)
            .add_systems(Update, submit_diff_jobs.in_set(JobSet::Submit))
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

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
struct PendingSnapshotDiff {
    before: Arc<SnapshotData>,
    after: Arc<SnapshotData>,
}

#[derive(Component)]
struct SnapshotDiffOutcome(SnapshotDiff);

fn submit_diff_jobs(
    pending: Populated<
        (Entity, &PendingSnapshotDiff, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<SnapshotDiffOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let before = Arc::clone(&request.before);
        let after = Arc::clone(&request.after);
        if submit.spawn(entity, Lane::Short, move || {
            SnapshotDiffOutcome(
                diff::SnapshotDiffer {
                    before: &before,
                    after: &after,
                }
                .compute(),
            )
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingSnapshotDiff>()
                .try_insert(OperationState::Running);
        }
    }
}

fn on_capture(
    event: On<UiEvent<UiSnapshotCaptureRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<SnapshotCaptureRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind: InspectorEffectKind::Error,
            message: message.to_string(),
        };
        session.dirty = true;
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
    writer.write(SnapshotCaptureRequest {
        correlation_id,
        label: Some(event.payload.label.clone()),
    });
}

fn on_delete(
    event: On<UiEvent<UiSnapshotDeleteRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<SnapshotDeleteRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind: InspectorEffectKind::Error,
            message: message.to_string(),
        };
        session.dirty = true;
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
    writer.write(SnapshotDeleteRequest {
        correlation_id,
        id: event.payload.id.clone(),
    });
}

fn on_pin(
    event: On<UiEvent<UiSnapshotPinRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<SnapshotPinRequest>,
) {
    let page = event.event_target();
    if let Ok(mut session) = sessions.get_mut(page)
        && !session.active_runtime.is_empty()
        && (targets.iter().any(|t| t.0.id == session.active_runtime)
            || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
    {
        let message = "Snapshots are only supported for the local runtime";
        session.status_error = Some(message.to_string());
        session.effect = InspectorEffect {
            revision: session.effect.revision.wrapping_add(1),
            kind: InspectorEffectKind::Error,
            message: message.to_string(),
        };
        session.dirty = true;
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
    writer.write(SnapshotPinRequest {
        correlation_id,
        id: event.payload.id.clone(),
        pinned: event.payload.pinned,
    });
}

fn on_diff(
    event: On<UiEvent<UiSnapshotDiffRequest>>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut InspectorSession>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<DiffPrepareRequest>,
) {
    let page = event.event_target();
    let mut runtime_generation = 0;
    let mut diff_generation = 0;
    if let Ok(mut session) = sessions.get_mut(page) {
        if !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
        {
            let message = "Snapshots are only supported for the local runtime";
            session.status_error = Some(message.to_string());
            session.effect = InspectorEffect {
                revision: session.effect.revision.wrapping_add(1),
                kind: InspectorEffectKind::Error,
                message: message.to_string(),
            };
            session.dirty = true;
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
    writer.write(DiffPrepareRequest {
        correlation_id,
        before_id: event.payload.before_id.clone(),
        after_id: event.payload.after_id.clone(),
        live: event.payload.live,
    });
}

fn collect_captures(
    mut captured: PopulatedMessageReader<SnapshotCaptured>,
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
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::CapturedSnapshot,
                    message: summary.id.clone(),
                };
                session.dirty = true;
            }
            Err(error) => {
                session.status_error = Some(error.clone());
                session.effect = InspectorEffect {
                    revision: session.effect.revision.wrapping_add(1),
                    kind: InspectorEffectKind::Error,
                    message: error.clone(),
                };
                session.dirty = true;
            }
        }
    }
}

fn collect_deletes(
    mut deleted: PopulatedMessageReader<SnapshotDeleted>,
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
    mut pinned: PopulatedMessageReader<SnapshotPinned>,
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
            session.effect = InspectorEffect {
                revision: session.effect.revision.wrapping_add(1),
                kind: InspectorEffectKind::Error,
                message: error.clone(),
            };
            session.dirty = true;
        } else {
            session.status_error = None;
            session.dirty = true;
        }
    }
}

fn collect_prepared_diffs(
    mut prepared: PopulatedMessageReader<DiffPrepared>,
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
                if let Ok(bundle) = OperationBundle::try_new("inspector.diff") {
                    commands.spawn((
                        bundle,
                        OperationTarget::new(page),
                        DiffRuntimeGeneration {
                            runtime_generation,
                            diff_generation,
                        },
                        PendingSnapshotDiff {
                            before: Arc::clone(before),
                            after: Arc::clone(after),
                        },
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
    jobs: Populated<
        (
            Entity,
            &OperationTarget,
            &DiffRuntimeGeneration,
            Option<&SnapshotDiffOutcome>,
            Option<&BlockingTaskFailed<SnapshotDiffOutcome>>,
        ),
        Or<(
            With<SnapshotDiffOutcome>,
            With<BlockingTaskFailed<SnapshotDiffOutcome>>,
        )>,
    >,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
    for (entity, target, generation, outcome, failed) in &jobs {
        commands.entity(entity).try_despawn();
        let Ok(mut session) = sessions.get_mut(target.0) else {
            continue;
        };
        if session.runtime_generation != generation.runtime_generation
            || session.diff_generation != generation.diff_generation
        {
            continue;
        }
        session.diff_pending = false;
        match (outcome, failed) {
            (Some(outcome), _) => {
                session.diff = Some(outcome.0.clone());
                session.status_error = None;
            }
            (None, Some(failed)) => {
                session.status_error = Some(failed.error.to_string());
            }
            (None, None) => continue,
        }
        session.dirty = true;
    }
}
