use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, InspectRemoteRequest, InspectRemoteResponse, RuntimeTargetRow, TraceBoundary,
    TraceQuery, WorldInspectQuery,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::UiIpcSet;
use vmux_ecs::service::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};
use vmux_inspect::{InspectWatchers, TraceRecordRequest, TraceSession};

use super::session::InspectorSession;
use super::socket_bridge::RuntimeTarget;

pub(super) struct ServiceInspectPlugin;

impl Plugin for ServiceInspectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ServiceProbeState>()
            .init_resource::<RemoteInspectSeq>()
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .add_message::<ServiceInspectControlRequest>()
            .add_systems(
                Update,
                (
                    discover_service_runtime,
                    dispatch_remote_queries.after(UiIpcSet::Dispatch),
                    dispatch_remote_trace_control.after(UiIpcSet::Dispatch),
                    tap_service_ipc_trace.after(ServiceMessageIngressSet),
                    receive_remote_responses.after(ServiceMessageIngressSet),
                    reap_orphaned_operations,
                )
                    .chain(),
            );
    }
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(super) struct ServiceRuntime;

#[derive(Resource, Default)]
pub(super) struct ServiceProbeState {
    pub(super) probed: bool,
    pub(super) probe_generation: u64,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct RuntimeScope<'w, 's> {
    targets: Query<'w, 's, (&'static RuntimeTarget, Has<ServiceRuntime>)>,
    local: Query<'w, 's, &'static vmux_inspect::RuntimeIdentity>,
}

impl RuntimeScope<'_, '_> {
    pub(super) fn is_service(&self, session: &InspectorSession) -> bool {
        !session.active_runtime.is_empty()
            && self
                .targets
                .iter()
                .any(|(target, is_service)| is_service && target.0.id == session.active_runtime)
    }

    pub(super) fn is_external(&self, session: &InspectorSession) -> bool {
        if session.active_runtime.is_empty() {
            return false;
        }
        if self
            .targets
            .iter()
            .any(|(target, _)| target.0.id == session.active_runtime)
        {
            return true;
        }
        let mut has_local = false;
        for identity in self.local.iter() {
            has_local = true;
            if identity.id == session.active_runtime {
                return false;
            }
        }
        has_local
    }

    pub(super) fn external_runtimes(&self) -> Vec<RuntimeTargetRow> {
        let mut service = Vec::new();
        let mut others = Vec::new();
        for (target, is_service) in &self.targets {
            if is_service {
                service.push(target.0.clone());
            } else {
                others.push(target.0.clone());
            }
        }
        others.sort_by(|left, right| left.id.cmp(&right.id));
        service.extend(others);
        service
    }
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

#[derive(bevy_ecs::system::SystemParam)]
struct RemoteSender<'w, 's> {
    seq: ResMut<'w, RemoteInspectSeq>,
    outbound: MessageWriter<'w, ServiceRequest>,
    commands: Commands<'w, 's>,
}

impl RemoteSender<'_, '_> {
    fn send(&mut self, page: Option<Entity>, generation: u64, request: &InspectRemoteRequest) {
        let Ok(payload_json) = serde_json::to_string(request) else {
            return;
        };
        self.seq.0 = self.seq.0.wrapping_add(1);
        let correlation_id = self.seq.0;
        self.commands.spawn(RemoteInspectOperation {
            correlation_id,
            page,
            generation,
        });
        self.outbound
            .write(ServiceRequest(ClientMessage::InspectRequest {
                correlation_id,
                payload_json,
            }));
    }
}

fn discover_service_runtime(
    watchers: Query<&InspectWatchers>,
    mut probe: ResMut<ServiceProbeState>,
    mut sender: RemoteSender,
) {
    if watchers.single().map_or(0, |w| w.count) == 0 {
        probe.probed = false;
        return;
    }
    if probe.probed {
        return;
    }
    probe.probed = true;
    probe.probe_generation = probe.probe_generation.wrapping_add(1).max(1);
    sender.send(
        None,
        probe.probe_generation,
        &InspectRemoteRequest::Runtimes,
    );
}

fn dispatch_remote_queries(
    service_targets: Query<&RuntimeTarget, With<ServiceRuntime>>,
    mut sessions: Query<(Entity, &mut InspectorSession)>,
    mut sender: RemoteSender,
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
        sender.send(Some(page), generation, &InspectRemoteRequest::Graph);
        sender.send(
            Some(page),
            generation,
            &InspectRemoteRequest::World(WorldInspectQuery {
                search: session.search.clone(),
                component_filter: (!session.component_filter.is_empty())
                    .then(|| session.component_filter.clone()),
                plugin_owner: (!session.plugin_owner.is_empty())
                    .then(|| session.plugin_owner.clone()),
                offset: session.offset,
                limit: session.entity_limit.clamp(100, 250),
            }),
        );
        sender.send(
            Some(page),
            generation,
            &InspectRemoteRequest::Trace(TraceQuery {
                boundary: session.trace_boundary,
                search: session.trace_search.clone(),
                entity: session.trace_entity,
                from_seq: session.trace_from_seq,
                to_seq: session.trace_to_seq,
                limit: session.trace_limit.clamp(200, 500),
            }),
        );
        if let Some(entity) = session.selected_entity {
            sender.send(
                Some(page),
                generation,
                &InspectRemoteRequest::Entity(entity),
            );
        }
        if let Some(ref resource) = session.selected_resource {
            sender.send(
                Some(page),
                generation,
                &InspectRemoteRequest::Resource(resource.clone()),
            );
        }
    }
}

fn dispatch_remote_trace_control(
    mut requests: MessageReader<ServiceInspectControlRequest>,
    mut sender: RemoteSender,
) {
    for req in requests.read() {
        sender.send(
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
    mut service_targets: Query<&mut RuntimeTarget, With<ServiceRuntime>>,
    mut sessions: Query<&mut InspectorSession>,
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
    pending: Query<(Entity, &RemoteInspectOperation)>,
    sessions: Query<&InspectorSession>,
    watchers: Query<&InspectWatchers>,
    probe: Res<ServiceProbeState>,
    mut commands: Commands,
) {
    let watcher_count = watchers.single().map_or(0, |w| w.count);
    for (op_entity, op) in &pending {
        let Some(page) = op.page else {
            if watcher_count == 0 || op.generation != probe.probe_generation {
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
