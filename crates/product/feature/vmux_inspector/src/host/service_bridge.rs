use bevy::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, InspectRemoteRequest, InspectRemoteResponse, RuntimeTargetRow, TraceBoundary,
    TraceQuery, WorldInspectQuery,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::service::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};
use vmux_inspect::{InspectWatchers, TraceRecordRequest, TraceSession};

use super::session::InspectorSession;

pub(super) struct ServiceInspectPlugin;

impl Plugin for ServiceInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ServiceRuntimeCatalog>()
            .init_resource::<RemoteInspectSeq>()
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .add_message::<ServiceInspectControlRequest>()
            .add_systems(
                Update,
                (
                    discover_service_runtime,
                    dispatch_remote_queries,
                    dispatch_remote_trace_control,
                    tap_service_ipc_trace.after(ServiceMessageIngressSet),
                    receive_remote_responses.after(ServiceMessageIngressSet),
                    reap_orphaned_operations,
                )
                    .chain(),
            );
    }
}

#[derive(Resource, Default)]
pub(super) struct ServiceRuntimeCatalog {
    pub(super) target: Option<RuntimeTargetRow>,
    pub(super) probed: bool,
}

#[derive(Resource, Default)]
struct RemoteInspectSeq(u64);

impl RemoteInspectSeq {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
}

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

fn send_remote(
    seq: &mut RemoteInspectSeq,
    outbound: &mut MessageWriter<ServiceRequest>,
    commands: &mut Commands,
    page: Option<Entity>,
    generation: u64,
    request: &InspectRemoteRequest,
) {
    let Ok(payload_json) = serde_json::to_string(request) else {
        return;
    };
    let correlation_id = seq.next();
    commands.spawn(RemoteInspectOperation {
        correlation_id,
        page,
        generation,
    });
    outbound.write(ServiceRequest(ClientMessage::InspectRequest {
        correlation_id,
        payload_json,
    }));
}

fn discover_service_runtime(
    watchers: Res<InspectWatchers>,
    mut catalog: ResMut<ServiceRuntimeCatalog>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if !watchers.is_active() {
        catalog.probed = false;
        return;
    }
    if catalog.probed {
        return;
    }
    catalog.probed = true;
    send_remote(
        &mut seq,
        &mut outbound,
        &mut commands,
        None,
        0,
        &InspectRemoteRequest::Runtimes,
    );
}

fn dispatch_remote_queries(
    catalog: Res<ServiceRuntimeCatalog>,
    mut sessions: Query<(Entity, &mut InspectorSession)>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Some(service) = catalog.target.as_ref() else {
        return;
    };
    for (page, mut session) in &mut sessions {
        if session.active_runtime != service.id || !session.remote_refresh_needed {
            continue;
        }
        session.remote_refresh_needed = false;
        let generation = session.runtime_generation;
        send_remote(
            &mut seq,
            &mut outbound,
            &mut commands,
            Some(page),
            generation,
            &InspectRemoteRequest::Graph,
        );
        send_remote(
            &mut seq,
            &mut outbound,
            &mut commands,
            Some(page),
            generation,
            &InspectRemoteRequest::World(WorldInspectQuery {
                search: session.search.clone(),
                component_filter: (!session.component_filter.is_empty())
                    .then(|| session.component_filter.clone()),
                plugin_owner: (!session.plugin_owner.is_empty())
                    .then(|| session.plugin_owner.clone()),
                offset: session.offset,
                limit: 100,
            }),
        );
        send_remote(
            &mut seq,
            &mut outbound,
            &mut commands,
            Some(page),
            generation,
            &InspectRemoteRequest::Trace(TraceQuery {
                boundary: session.trace_boundary,
                search: session.trace_search.clone(),
                entity: session.trace_entity,
                from_seq: session.trace_from_seq,
                to_seq: session.trace_to_seq,
                limit: 200,
            }),
        );
        if let Some(entity) = session.selected_entity {
            send_remote(
                &mut seq,
                &mut outbound,
                &mut commands,
                Some(page),
                generation,
                &InspectRemoteRequest::Entity(entity),
            );
        }
        if let Some(ref resource) = session.selected_resource {
            send_remote(
                &mut seq,
                &mut outbound,
                &mut commands,
                Some(page),
                generation,
                &InspectRemoteRequest::Resource(resource.clone()),
            );
        }
    }
}

fn dispatch_remote_trace_control(
    mut requests: MessageReader<ServiceInspectControlRequest>,
    mut seq: ResMut<RemoteInspectSeq>,
    mut outbound: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for req in requests.read() {
        send_remote(
            &mut seq,
            &mut outbound,
            &mut commands,
            Some(req.page),
            req.generation,
            &InspectRemoteRequest::TraceControl {
                recording: req.recording,
                clear: req.clear,
            },
        );
    }
}

fn receive_remote_responses(
    mut inbound: MessageReader<ServiceInbound>,
    pending: Query<(Entity, &RemoteInspectOperation)>,
    mut catalog: ResMut<ServiceRuntimeCatalog>,
    mut sessions: Query<&mut InspectorSession>,
    mut commands: Commands,
) {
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
                    catalog.target = Some(row);
                    for mut session in &mut sessions {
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
}

fn reap_orphaned_operations(
    pending: Query<(Entity, &RemoteInspectOperation)>,
    sessions: Query<&InspectorSession>,
    mut commands: Commands,
) {
    for (op_entity, op) in &pending {
        let Some(page) = op.page else {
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
    session: Option<Res<TraceSession>>,
    mut outbound: MessageReader<ServiceRequest>,
    mut inbound: MessageReader<ServiceInbound>,
    mut records: MessageWriter<TraceRecordRequest>,
) {
    if !session.is_some_and(|s| s.recording) {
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
