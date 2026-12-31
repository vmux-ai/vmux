use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, InspectRemoteRequest, InspectRemoteResponse, TraceBoundary, TraceQuery,
    WorldInspectQuery,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::{PageHydration, PageHydrationSet, PageHydrationState};
use vmux_inspect::{TraceRecordRequest, TraceSession, Watchers};
use vmux_transport::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};

use super::InspectorStage;
use super::session::Session;
use super::socket_bridge::RuntimeTarget;
use crate::InspectorPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ServiceInspectStage {
    Request,
    Receive,
}

pub(super) struct ServiceInspectPlugin;

impl Plugin for ServiceInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RemoteInspectSeq>()
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .add_message::<ServiceInspectControlRequest>()
            .configure_sets(
                Update,
                (
                    ServiceInspectStage::Request.in_set(InspectorStage::Sync),
                    ServiceInspectStage::Receive,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    discover_service_runtime.after(PageHydrationSet::Complete),
                    send_remote_queries,
                    send_remote_trace_control,
                )
                    .chain()
                    .in_set(ServiceInspectStage::Request),
            )
            .add_systems(
                Update,
                (
                    tap_service_ipc_trace.after(ServiceMessageIngressSet),
                    receive_remote_responses.after(ServiceMessageIngressSet),
                    reap_orphaned_operations,
                )
                    .chain()
                    .in_set(ServiceInspectStage::Receive),
            );
        let world = app.world_mut();
        if world
            .query::<&ServiceProbeState>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Service inspect probe"),
                ServiceProbeState::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct ServiceRuntime;

#[derive(Component, Default)]
pub(super) struct ServiceProbeState {
    pub(super) probed: bool,
    pub(super) probe_generation: u64,
}

#[derive(Resource, Default)]
struct RemoteInspectSeq(u64);

#[derive(Message, Clone)]
pub(super) struct ServiceInspectControlRequest {
    pub(super) page: Entity,
    pub(super) generation: u64,
    pub(super) recording: Option<bool>,
    pub(super) clear: bool,
}

#[derive(Component)]
struct RemoteInspectOperation {
    correlation_id: u64,
    page: Option<Entity>,
    generation: u64,
}

fn discover_service_runtime(
    hydration: Query<&PageHydration<InspectorPlugin>>,
    watchers: Query<&Watchers>,
    If(mut probe): If<Single<&mut ServiceProbeState>>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if hydration
        .single()
        .is_ok_and(|state| state.state == PageHydrationState::Dormant)
    {
        return;
    }
    if watchers.single().map_or(0, |w| w.count) == 0 {
        probe.probed = false;
        return;
    }
    if probe.probed {
        return;
    }
    probe.probed = true;
    probe.probe_generation = probe.probe_generation.wrapping_add(1).max(1);
    let Ok(payload_json) = serde_json::to_string(&InspectRemoteRequest::Runtimes) else {
        return;
    };
    seq.0 = seq.0.wrapping_add(1);
    let correlation_id = seq.0;
    commands.spawn(RemoteInspectOperation {
        correlation_id,
        page: None,
        generation: probe.probe_generation,
    });
    outbound.write(ServiceRequest(ClientMessage::InspectRequest {
        correlation_id,
        payload_json,
    }));
}

fn send_remote_queries(
    service_targets: Populated<&RuntimeTarget, With<ServiceRuntime>>,
    mut sessions: Populated<(Entity, &mut Session)>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Some(service) = service_targets.iter().next() else {
        return;
    };
    for (page, mut session) in &mut sessions {
        if session.active_runtime != service.0.id || !session.remote_refresh_needed {
            continue;
        }
        session.remote_refresh_needed = false;
        let generation = session.runtime_generation;
        let mut batch = vec![
            InspectRemoteRequest::Graph,
            InspectRemoteRequest::World(WorldInspectQuery {
                search: session.search.clone(),
                component_filter: (!session.component_filter.is_empty())
                    .then(|| session.component_filter.clone()),
                plugin_owner: (!session.plugin_owner.is_empty())
                    .then(|| session.plugin_owner.clone()),
                offset: session.offset,
                limit: session.entity_limit.clamp(100, 250),
            }),
            InspectRemoteRequest::Trace(TraceQuery {
                boundary: session.trace_boundary,
                search: session.trace_search.clone(),
                entity: session.trace_entity,
                from_seq: session.trace_from_seq,
                to_seq: session.trace_to_seq,
                limit: session.trace_limit.clamp(200, 500),
            }),
        ];
        if let Some(entity) = session.selected_entity {
            batch.push(InspectRemoteRequest::Entity(entity));
        }
        if let Some(ref resource) = session.selected_resource {
            batch.push(InspectRemoteRequest::Resource(resource.clone()));
        }
        for request in &batch {
            let Ok(payload_json) = serde_json::to_string(request) else {
                continue;
            };
            seq.0 = seq.0.wrapping_add(1);
            let correlation_id = seq.0;
            commands.spawn(RemoteInspectOperation {
                correlation_id,
                page: Some(page),
                generation,
            });
            outbound.write(ServiceRequest(ClientMessage::InspectRequest {
                correlation_id,
                payload_json,
            }));
        }
    }
}

fn send_remote_trace_control(
    mut requests: PopulatedMessageReader<ServiceInspectControlRequest>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for req in requests.read() {
        let Ok(payload_json) = serde_json::to_string(&InspectRemoteRequest::TraceControl {
            recording: req.recording,
            clear: req.clear,
        }) else {
            continue;
        };
        seq.0 = seq.0.wrapping_add(1);
        let correlation_id = seq.0;
        commands.spawn(RemoteInspectOperation {
            correlation_id,
            page: Some(req.page),
            generation: req.generation,
        });
        outbound.write(ServiceRequest(ClientMessage::InspectRequest {
            correlation_id,
            payload_json,
        }));
    }
}

fn receive_remote_responses(
    mut inbound: PopulatedMessageReader<ServiceInbound>,
    pending: Query<(Entity, &RemoteInspectOperation)>,
    mut service_targets: Query<&mut RuntimeTarget, With<ServiceRuntime>>,
    mut sessions: Query<&mut Session>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut should_wake = false;
    for event in inbound.read() {
        let ServiceMessage::InspectResponse {
            correlation_id,
            payload_json,
            error,
        } = &event.0
        else {
            continue;
        };
        let Some((op_entity, op)) = pending
            .iter()
            .find(|(_, op)| op.correlation_id == *correlation_id)
        else {
            continue;
        };
        let target_page = op.page;
        let expected_gen = op.generation;
        commands.entity(op_entity).try_despawn();

        if let Some(err) = error {
            if let Some(page) = target_page
                && let Ok(mut session) = sessions.get_mut(page)
                && session.runtime_generation == expected_gen
            {
                session.status_error = Some(err.clone());
                session.dirty = true;
            }
            continue;
        }
        let Some(json) = payload_json else {
            continue;
        };
        let Ok(response) = serde_json::from_str::<InspectRemoteResponse>(json) else {
            continue;
        };
        match response {
            InspectRemoteResponse::Runtimes(mut rows) => {
                if let Some(mut row) = rows.pop() {
                    row.status = ConnectionStatus::Connected;
                    if let Some(mut existing) = service_targets.iter_mut().next() {
                        existing.0 = row;
                    } else {
                        commands.spawn((RuntimeTarget(row), ServiceRuntime));
                    }
                    for mut session in &mut sessions {
                        if session.remote_refresh_needed {
                            should_wake = true;
                        }
                        session.dirty = true;
                    }
                }
            }
            other => {
                let Some(page) = target_page else {
                    continue;
                };
                let Ok(mut session) = sessions.get_mut(page) else {
                    continue;
                };
                if session.runtime_generation != expected_gen {
                    continue;
                }
                match other {
                    InspectRemoteResponse::Graph(graph) => session.graph = graph,
                    InspectRemoteResponse::World(world) => session.world = world,
                    InspectRemoteResponse::Entity(detail) => session.entity_detail = detail,
                    InspectRemoteResponse::Resource(detail) => session.resource_detail = detail,
                    InspectRemoteResponse::Trace(trace) => session.trace = trace,
                    InspectRemoteResponse::TraceControl { recording } => {
                        session.trace.recording = recording;
                        session.remote_refresh_needed = true;
                        should_wake = true;
                    }
                    InspectRemoteResponse::SnapshotsList(snapshots) => {
                        session.snapshots = snapshots;
                    }
                    InspectRemoteResponse::SnapshotCaptured(summary) => {
                        session.snapshots.insert(0, summary);
                    }
                    InspectRemoteResponse::Runtimes(_) => {}
                }
                session.dirty = true;
            }
        }
    }
    if should_wake && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn reap_orphaned_operations(
    pending: Populated<(Entity, &RemoteInspectOperation)>,
    sessions: Query<&Session>,
    watchers: Query<&Watchers>,
    probes: Query<&ServiceProbeState>,
    mut commands: Commands,
) {
    let watcher_count = watchers.single().map_or(0, |w| w.count);
    let probe_generation = probes.single().map_or(0, |probe| probe.probe_generation);
    for (op_entity, op) in &pending {
        let Some(page) = op.page else {
            if watcher_count == 0 || op.generation != probe_generation {
                commands.entity(op_entity).try_despawn();
            }
            continue;
        };
        let alive = sessions
            .get(page)
            .is_ok_and(|session| session.runtime_generation == op.generation);
        if !alive {
            commands.entity(op_entity).try_despawn();
        }
    }
}

fn tap_service_ipc_trace(
    session: Query<&TraceSession>,
    mut outbound: MessageReader<ServiceRequest>,
    mut inbound: MessageReader<ServiceInbound>,
    mut records: MessageWriter<TraceRecordRequest>,
) {
    if !session.iter().any(|s| s.recording) {
        outbound.clear();
        inbound.clear();
        return;
    }
    for req in outbound.read() {
        let debug = format!("{:?}", req.0);
        let variant = debug.split(['{', '(', ' ']).next().unwrap_or("Unknown");
        records.write(TraceRecordRequest {
            boundary: TraceBoundary::ServiceIpc,
            type_name: format!("ClientMessage::{variant}"),
            summary: format!("outbound {variant}"),
            entity: None,
            correlation_id: None,
            producer: "Desktop".to_string(),
            consumer: "Service".to_string(),
            byte_size: 0,
        });
    }
    for msg in inbound.read() {
        let debug = format!("{:?}", msg.0);
        let variant = debug.split(['{', '(', ' ']).next().unwrap_or("Unknown");
        records.write(TraceRecordRequest {
            boundary: TraceBoundary::ServiceIpc,
            type_name: format!("ServiceMessage::{variant}"),
            summary: format!("inbound {variant}"),
            entity: None,
            correlation_id: None,
            producer: "Service".to_string(),
            consumer: "Desktop".to_string(),
            byte_size: 0,
        });
    }
}
