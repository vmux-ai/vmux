use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::inspect::{TraceBoundary, TraceQuery, WorldInspectQuery};
use vmux_api::protocol::{AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::{
    InspectDiffPrepareRequest, InspectEntityRequest, InspectGraphRequest, InspectResourceRequest,
    InspectRuntimesRequest, InspectSnapshotCaptureRequest, InspectSnapshotsListRequest,
    InspectTraceControlRequest, InspectTraceQueryRequest, InspectWorldRequest,
};
use vmux_tool::{
    AddedTool, ToolDispatchSet, ToolQuery, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet,
};

use super::super::InspectCorrelationSeq;
use super::{InspectToolRouteSet, PendingToolReply};

pub(super) struct ToolDispatchPlugin;

impl Plugin for ToolDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (runtimes, graph, world, entity, snapshot, diff, trace).in_set(ToolDispatchSet),
        )
        .add_systems(
            Update,
            (
                route_world_queries,
                route_snapshot_queries,
                route_trace_queries,
            )
                .in_set(InspectToolRouteSet)
                .in_set(ToolQueryRouteSet),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectRuntimesTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectGraphTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectWorldTool {
    search: Option<String>,
    component: Option<String>,
    plugin: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectEntityTool {
    entity: Option<u64>,
    resource: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectSnapshotTool {
    capture: Option<bool>,
    label: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectDiffTool {
    before: String,
    after: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InspectTraceTool {
    recording: Option<bool>,
    clear: Option<bool>,
    boundary: Option<String>,
    search: Option<String>,
    entity: Option<u64>,
    from_seq: Option<u64>,
    to_seq: Option<u64>,
    limit: Option<u32>,
}

#[vmux_api::agent]
struct AgentInspectRuntimes;

#[vmux_api::agent]
struct AgentInspectGraph;

#[vmux_api::agent]
struct AgentInspectWorld {
    search: String,
    component: Option<String>,
    plugin: Option<String>,
    offset: u32,
    limit: u32,
}

#[vmux_api::agent]
struct AgentInspectEntity {
    entity: Option<u64>,
    resource: Option<String>,
}

#[vmux_api::agent]
pub(in crate::host) struct AgentInspectSnapshot {
    pub(in crate::host) capture: bool,
    pub(in crate::host) label: Option<String>,
}

#[vmux_api::agent]
struct AgentInspectDiff {
    before: String,
    after: Option<String>,
}

#[vmux_api::agent]
struct AgentInspectTrace {
    recording: Option<bool>,
    clear: bool,
    boundary: Option<String>,
    search: String,
    entity: Option<u64>,
    from_seq: Option<u64>,
    to_seq: Option<u64>,
    limit: u32,
}

#[derive(SystemParam)]
pub(super) struct ProbeRouter<'w, 's> {
    handled: MessageWriter<'w, ToolQueryHandled>,
    seq: ResMut<'w, InspectCorrelationSeq>,
    commands: Commands<'w, 's>,
    service_requests: MessageWriter<'w, ServiceRequest>,
    runtimes: MessageWriter<'w, InspectRuntimesRequest>,
    graphs: MessageWriter<'w, InspectGraphRequest>,
    worlds: MessageWriter<'w, InspectWorldRequest>,
    entities: MessageWriter<'w, InspectEntityRequest>,
    resources: MessageWriter<'w, InspectResourceRequest>,
    captures: MessageWriter<'w, InspectSnapshotCaptureRequest>,
    lists: MessageWriter<'w, InspectSnapshotsListRequest>,
    diffs: MessageWriter<'w, InspectDiffPrepareRequest>,
    trace_queries: MessageWriter<'w, InspectTraceQueryRequest>,
    trace_controls: MessageWriter<'w, InspectTraceControlRequest>,
}

impl ProbeRouter<'_, '_> {
    fn claim(&mut self, request_id: AgentRequestId) -> u64 {
        self.seq.0 = self.seq.0.wrapping_add(1);
        let correlation_id = self.seq.0;
        self.commands.spawn(PendingToolReply {
            correlation_id,
            request_id,
        });
        correlation_id
    }

    fn fail(&mut self, request_id: AgentRequestId, error: String) {
        self.service_requests
            .write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(request_id, Err(error)),
            )));
    }
}

fn runtimes(mut commands: Commands, calls: Query<Entity, AddedTool<InspectRuntimesTool>>) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectRuntimes)));
    }
}

fn graph(mut commands: Commands, calls: Query<Entity, AddedTool<InspectGraphTool>>) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectGraph)));
    }
}

fn world(
    mut commands: Commands,
    calls: Query<(Entity, &InspectWorldTool), AddedTool<InspectWorldTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectWorld {
                search: args.search.clone().unwrap_or_default(),
                component: args.component.clone(),
                plugin: args.plugin.clone(),
                offset: args.offset.unwrap_or(0),
                limit: args.limit.unwrap_or(100),
            })));
    }
}

fn entity(
    mut commands: Commands,
    calls: Query<(Entity, &InspectEntityTool), AddedTool<InspectEntityTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectEntity {
                entity: args.entity,
                resource: args.resource.clone(),
            })));
    }
}

fn snapshot(
    mut commands: Commands,
    calls: Query<(Entity, &InspectSnapshotTool), AddedTool<InspectSnapshotTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectSnapshot {
                capture: args.capture.unwrap_or(false),
                label: args.label.clone(),
            })));
    }
}

fn diff(
    mut commands: Commands,
    calls: Query<(Entity, &InspectDiffTool), AddedTool<InspectDiffTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectDiff {
                before: args.before.clone(),
                after: args.after.clone(),
            })));
    }
}

fn trace(
    mut commands: Commands,
    calls: Query<(Entity, &InspectTraceTool), AddedTool<InspectTraceTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectTrace {
                recording: args.recording,
                clear: args.clear.unwrap_or(false),
                boundary: args.boundary.clone(),
                search: args.search.clone().unwrap_or_default(),
                entity: args.entity,
                from_seq: args.from_seq,
                to_seq: args.to_seq,
                limit: args.limit.unwrap_or(200),
            })));
    }
}

fn route_world_queries(mut queries: MessageReader<ToolQueryRequest>, mut router: ProbeRouter) {
    for request in queries.read() {
        let id = request.query.id.as_str();
        if id == AgentInspectRuntimes::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectRuntimes>() {
                Ok(Some(_)) => {
                    let correlation_id = router.claim(request.request_id);
                    router
                        .runtimes
                        .write(InspectRuntimesRequest { correlation_id });
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        } else if id == AgentInspectGraph::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectGraph>() {
                Ok(Some(_)) => {
                    let correlation_id = router.claim(request.request_id);
                    router.graphs.write(InspectGraphRequest { correlation_id });
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        } else if id == AgentInspectWorld::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectWorld>() {
                Ok(Some(args)) => {
                    let correlation_id = router.claim(request.request_id);
                    router.worlds.write(InspectWorldRequest {
                        correlation_id,
                        query: WorldInspectQuery {
                            search: args.search,
                            component_filter: args.component,
                            plugin_owner: args.plugin,
                            offset: args.offset,
                            limit: args.limit,
                        },
                    });
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        } else if id == AgentInspectEntity::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectEntity>() {
                Ok(Some(args)) => {
                    if let Some(entity) = args.entity {
                        let correlation_id = router.claim(request.request_id);
                        router.entities.write(InspectEntityRequest {
                            correlation_id,
                            entity,
                        });
                    } else if let Some(name) = args.resource {
                        let correlation_id = router.claim(request.request_id);
                        router.resources.write(InspectResourceRequest {
                            correlation_id,
                            name,
                        });
                    } else {
                        router.fail(
                            request.request_id,
                            "inspect_entity requires either entity or resource".to_string(),
                        );
                    }
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        }
    }
}

fn route_snapshot_queries(mut queries: MessageReader<ToolQueryRequest>, mut router: ProbeRouter) {
    for request in queries.read() {
        let id = request.query.id.as_str();
        if id == AgentInspectSnapshot::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectSnapshot>() {
                Ok(Some(args)) => {
                    let correlation_id = router.claim(request.request_id);
                    if args.capture {
                        router.captures.write(InspectSnapshotCaptureRequest {
                            correlation_id,
                            label: args.label,
                        });
                    } else {
                        router
                            .lists
                            .write(InspectSnapshotsListRequest { correlation_id });
                    }
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        } else if id == AgentInspectDiff::id() {
            router.handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectDiff>() {
                Ok(Some(args)) => {
                    let correlation_id = router.claim(request.request_id);
                    router.diffs.write(InspectDiffPrepareRequest {
                        correlation_id,
                        before_id: args.before,
                        live: args.after.is_none(),
                        after_id: args.after,
                    });
                }
                Ok(None) => {}
                Err(error) => router.fail(request.request_id, error),
            }
        }
    }
}

fn route_trace_queries(mut queries: MessageReader<ToolQueryRequest>, mut router: ProbeRouter) {
    for request in queries.read() {
        if request.query.id.as_str() != AgentInspectTrace::id() {
            continue;
        }
        router.handled.write(ToolQueryHandled(request.request_id));
        match request.query.decode::<AgentInspectTrace>() {
            Ok(Some(args)) => {
                if args.recording.is_some() || args.clear {
                    router.trace_controls.write(InspectTraceControlRequest {
                        correlation_id: 0,
                        recording: args.recording,
                        clear: args.clear,
                    });
                }
                let boundary = args.boundary.as_deref().and_then(|raw| match raw {
                    "ui_to_host" | "UiToHost" => Some(TraceBoundary::UiToHost),
                    "host_to_ui" | "HostToUi" => Some(TraceBoundary::HostToUi),
                    "ecs" | "EcsMessage" => Some(TraceBoundary::EcsMessage),
                    "job" | "process_job" | "ProcessJob" => Some(TraceBoundary::ProcessJob),
                    "service" | "service_ipc" | "ServiceIpc" => Some(TraceBoundary::ServiceIpc),
                    "mutation" | "inspector_mutation" | "InspectorMutation" => {
                        Some(TraceBoundary::InspectorMutation)
                    }
                    _ => None,
                });
                let correlation_id = router.claim(request.request_id);
                router.trace_queries.write(InspectTraceQueryRequest {
                    correlation_id,
                    query: TraceQuery {
                        boundary,
                        search: args.search,
                        entity: args.entity,
                        from_seq: args.from_seq,
                        to_seq: args.to_seq,
                        limit: args.limit,
                    },
                });
            }
            Ok(None) => {}
            Err(error) => router.fail(request.request_id, error),
        }
    }
}
