use std::sync::Arc;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageWriter, On, Or,
    Populated, PopulatedMessageReader, Query, Res, ResMut, With, Without,
};
use bevy_ecs::world::DeferredWorld;
use vmux_api::inspect::{InspectorEffect, InspectorEffectKind, SnapshotData, SnapshotDiff};
use vmux_ecs::{JobWake, Operation, OperationBundle, OperationState, OperationTarget};
use vmux_inspect::{
    DiffPrepareRequest, DiffPrepared, InspectProbeUpdateSet, RuntimeIdentity,
    SnapshotCaptureRequest as ProbeSnapshotCaptureRequest, SnapshotCaptured,
    SnapshotDeleteRequest as ProbeSnapshotDeleteRequest, SnapshotDeleted,
    SnapshotPinRequest as ProbeSnapshotPinRequest, SnapshotPinned, diff,
};
use vmux_job::{
    JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};

use super::socket_bridge::RuntimeTarget;
use super::{InspectCorrelationSeq, InspectorStage, Session};
use crate::{
    SnapshotCaptureRequest, SnapshotDeleteRequest, SnapshotDiffRequest, SnapshotPinRequest,
};

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InspectCorrelationSeq>()
            .add_plugins(WorkerTaskPlugin::<SnapshotDiffOutcome>::default())
            .add_observer(on_error)
            .add_systems(
                Update,
                (capture, delete, pin, diff).in_set(InspectorStage::Handle),
            )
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
            Without<WorkerTaskRunning<SnapshotDiffOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let before = Arc::clone(&request.before);
        let after = Arc::clone(&request.after);
        let task = move |_| {
            let differ = diff::SnapshotDiffer {
                before: &before,
                after: &after,
            };
            SnapshotDiffOutcome(SnapshotDiff::from(differ))
        };
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            task,
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSnapshotDiff>()
                .try_insert(OperationState::Running);
        }
    }
}

const LOCAL_ONLY_ERROR: &str = "Snapshots are only supported for the local runtime";

#[derive(EntityEvent)]
struct SnapshotError(#[event_target] Entity, String);

fn on_error(trigger: On<SnapshotError>, mut sessions: Query<&mut Session>) {
    let Ok(mut session) = sessions.get_mut(trigger.0) else {
        return;
    };
    session.status_error = Some(trigger.1.clone());
    session.effect = InspectorEffect {
        revision: session.effect.revision.wrapping_add(1),
        kind: InspectorEffectKind::Error,
        message: trigger.1.clone(),
    };
    session.dirty = true;
}

fn capture(
    mut requests: PopulatedMessageReader<SnapshotCaptureRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&RuntimeIdentity>,
    sessions: Query<&Session>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<ProbeSnapshotCaptureRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        if let Ok(session) = sessions.get(page)
            && !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
        {
            commands.trigger(SnapshotError(page, LOCAL_ONLY_ERROR.into()));
            continue;
        }
        seq.0 = seq.0.wrapping_add(1);
        commands.spawn((
            PendingPageCapture,
            PendingPageSnapshot {
                correlation_id: seq.0,
                page,
            },
        ));
        writer.write(ProbeSnapshotCaptureRequest {
            correlation_id: seq.0,
            label: Some(request.label.clone()),
        });
    }
}

fn delete(
    mut requests: PopulatedMessageReader<SnapshotDeleteRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&RuntimeIdentity>,
    sessions: Query<&Session>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<ProbeSnapshotDeleteRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        if let Ok(session) = sessions.get(page)
            && !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
        {
            commands.trigger(SnapshotError(page, LOCAL_ONLY_ERROR.into()));
            continue;
        }
        seq.0 = seq.0.wrapping_add(1);
        commands.spawn((
            PendingPageDelete,
            PendingPageSnapshot {
                correlation_id: seq.0,
                page,
            },
        ));
        writer.write(ProbeSnapshotDeleteRequest {
            correlation_id: seq.0,
            id: request.id.clone(),
        });
    }
}

fn pin(
    mut requests: PopulatedMessageReader<SnapshotPinRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&RuntimeIdentity>,
    sessions: Query<&Session>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<ProbeSnapshotPinRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        if let Ok(session) = sessions.get(page)
            && !session.active_runtime.is_empty()
            && (targets.iter().any(|t| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)))
        {
            commands.trigger(SnapshotError(page, LOCAL_ONLY_ERROR.into()));
            continue;
        }
        seq.0 = seq.0.wrapping_add(1);
        commands.spawn((
            PendingPagePin,
            PendingPageSnapshot {
                correlation_id: seq.0,
                page,
            },
        ));
        writer.write(ProbeSnapshotPinRequest {
            correlation_id: seq.0,
            id: request.id.clone(),
            pinned: request.pinned,
        });
    }
}

fn diff(
    mut requests: PopulatedMessageReader<SnapshotDiffRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&RuntimeIdentity>,
    mut sessions: Query<&mut Session>,
    mut seq: ResMut<InspectCorrelationSeq>,
    mut commands: Commands,
    mut writer: MessageWriter<DiffPrepareRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        let (mut runtime_generation, mut diff_generation) = (0, 0);
        if let Ok(mut session) = sessions.get_mut(page) {
            if !session.active_runtime.is_empty()
                && (targets.iter().any(|t| t.0.id == session.active_runtime)
                    || (!local.is_empty()
                        && !local.iter().any(|id| id.id == session.active_runtime)))
            {
                commands.trigger(SnapshotError(page, LOCAL_ONLY_ERROR.into()));
                continue;
            }
            runtime_generation = session.runtime_generation;
            session.diff_generation = session.diff_generation.wrapping_add(1).max(1);
            diff_generation = session.diff_generation;
        }
        seq.0 = seq.0.wrapping_add(1);
        commands.spawn(PendingPageDiff {
            correlation_id: seq.0,
            page,
            runtime_generation,
            diff_generation,
            before_id: request.before_id.clone(),
            after_id: request.after_id.clone(),
            live: request.live,
        });
        writer.write(DiffPrepareRequest {
            correlation_id: seq.0,
            before_id: request.before_id.clone(),
            after_id: request.after_id.clone(),
            live: request.live,
        });
    }
}

fn collect_captures(
    mut captured: PopulatedMessageReader<SnapshotCaptured>,
    pending: Query<(Entity, &PendingPageSnapshot), With<PendingPageCapture>>,
    mut sessions: Query<&mut Session>,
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
                commands.trigger(SnapshotError(page, error.clone()));
            }
        }
    }
}

fn collect_deletes(
    mut deleted: PopulatedMessageReader<SnapshotDeleted>,
    pending: Query<(Entity, &PendingPageSnapshot), With<PendingPageDelete>>,
    mut sessions: Query<&mut Session>,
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
    mut sessions: Query<&mut Session>,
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
            commands.trigger(SnapshotError(page, error.clone()));
        } else {
            session.status_error = None;
            session.dirty = true;
        }
    }
}

fn collect_prepared_diffs(
    mut prepared: PopulatedMessageReader<DiffPrepared>,
    pending: Query<(Entity, &PendingPageDiff)>,
    mut sessions: Query<&mut Session>,
    mut commands: Commands,
) {
    for event in prepared.read() {
        let Some((pending_entity, item)) = pending
            .iter()
            .find(|(_, item)| item.correlation_id == event.correlation_id)
        else {
            continue;
        };
        let (page, runtime_generation, diff_generation, live) = (
            item.page,
            item.runtime_generation,
            item.diff_generation,
            item.live,
        );
        let (before_id, after_id) = (item.before_id.clone(), item.after_id.clone());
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
            Option<&WorkerTaskFailed<SnapshotDiffOutcome>>,
        ),
        Or<(
            With<SnapshotDiffOutcome>,
            With<WorkerTaskFailed<SnapshotDiffOutcome>>,
        )>,
    >,
    mut sessions: Query<&mut Session>,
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
