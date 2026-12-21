use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::inspect::{TraceBoundary, TraceQuery, WorldInspectQuery};
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
};
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::{
    InspectDiffPrepareRequest, InspectEntityRequest, InspectGraphRequest, InspectResourceRequest,
    InspectRuntimesRequest, InspectSnapshotCaptureRequest, InspectSnapshotsListRequest,
    InspectTraceControlRequest, InspectTraceQueryRequest, InspectWorldRequest,
};
use vmux_tool::{AddedTool, ToolDispatchSet, ToolQuery, ToolQueryAppExt, ToolQueryMessage};

use super::super::InspectCorrelationSeq;
use super::PendingToolReply;

pub(super) struct ToolDispatchPlugin;

impl Plugin for ToolDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_tool_query::<AgentInspectRuntimes>()
            .add_tool_query::<AgentInspectGraph>()
            .add_tool_query::<AgentInspectWorld>()
            .add_tool_query::<AgentInspectEntity>()
            .add_tool_query::<AgentInspectSnapshot>()
            .add_tool_query::<AgentInspectDiff>()
            .add_tool_query::<AgentInspectTrace>()
            .add_systems(
                Update,
                (runtimes, graph, world, entity, snapshot, diff, trace).in_set(ToolDispatchSet),
            )
            .add_systems(
                PostUpdate,
                (
                    route_world_queries,
                    route_snapshot_queries,
                    route_trace_queries,
                ),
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
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectRuntimes,
            ))));
    }
}

fn graph(mut commands: Commands, calls: Query<Entity, AddedTool<InspectGraphTool>>) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectGraph,
            ))));
    }
}

fn world(
    mut commands: Commands,
    calls: Query<(Entity, &InspectWorldTool), AddedTool<InspectWorldTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectWorld {
                    search: args.search.clone().unwrap_or_default(),
                    component: args.component.clone(),
                    plugin: args.plugin.clone(),
                    offset: args.offset.unwrap_or(0),
                    limit: args.limit.unwrap_or(100),
                },
            ))));
    }
}

fn entity(
    mut commands: Commands,
    calls: Query<(Entity, &InspectEntityTool), AddedTool<InspectEntityTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectEntity {
                    entity: args.entity,
                    resource: args.resource.clone(),
                },
            ))));
    }
}

fn snapshot(
    mut commands: Commands,
    calls: Query<(Entity, &InspectSnapshotTool), AddedTool<InspectSnapshotTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectSnapshot {
                    capture: args.capture.unwrap_or(false),
                    label: args.label.clone(),
                },
            ))));
    }
}

fn diff(
    mut commands: Commands,
    calls: Query<(Entity, &InspectDiffTool), AddedTool<InspectDiffTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectDiff {
                    before: args.before.clone(),
                    after: args.after.clone(),
                },
            ))));
    }
}

fn trace(
    mut commands: Commands,
    calls: Query<(Entity, &InspectTraceTool), AddedTool<InspectTraceTool>>,
) {
    for (entity, args) in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentInspectTrace {
                    recording: args.recording,
                    clear: args.clear.unwrap_or(false),
                    boundary: args.boundary.clone(),
                    search: args.search.clone().unwrap_or_default(),
                    entity: args.entity,
                    from_seq: args.from_seq,
                    to_seq: args.to_seq,
                    limit: args.limit.unwrap_or(200),
                },
            ))));
    }
}

fn route_world_queries(
    mut runtimes: MessageReader<ToolQueryMessage<AgentInspectRuntimes>>,
    mut graphs: MessageReader<ToolQueryMessage<AgentInspectGraph>>,
    mut worlds: MessageReader<ToolQueryMessage<AgentInspectWorld>>,
    mut entities: MessageReader<ToolQueryMessage<AgentInspectEntity>>,
    mut router: ProbeRouter,
) {
    for request in runtimes.read() {
        let correlation_id = router.claim(request.request_id);
        router
            .runtimes
            .write(InspectRuntimesRequest { correlation_id });
    }
    for request in graphs.read() {
        let correlation_id = router.claim(request.request_id);
        router.graphs.write(InspectGraphRequest { correlation_id });
    }
    for request in worlds.read() {
        let correlation_id = router.claim(request.request_id);
        router.worlds.write(InspectWorldRequest {
            correlation_id,
            query: WorldInspectQuery {
                search: request.payload.search.clone(),
                component_filter: request.payload.component.clone(),
                plugin_owner: request.payload.plugin.clone(),
                offset: request.payload.offset,
                limit: request.payload.limit,
            },
        });
    }
    for request in entities.read() {
        if let Some(entity) = request.payload.entity {
            let correlation_id = router.claim(request.request_id);
            router.entities.write(InspectEntityRequest {
                correlation_id,
                entity,
            });
        } else if let Some(name) = &request.payload.resource {
            let correlation_id = router.claim(request.request_id);
            router.resources.write(InspectResourceRequest {
                correlation_id,
                name: name.clone(),
            });
        } else {
            router.fail(
                request.request_id,
                "inspect_entity requires either entity or resource".to_string(),
            );
        }
    }
}

fn route_snapshot_queries(
    mut snapshots: MessageReader<ToolQueryMessage<AgentInspectSnapshot>>,
    mut diffs: MessageReader<ToolQueryMessage<AgentInspectDiff>>,
    mut router: ProbeRouter,
) {
    for request in snapshots.read() {
        let correlation_id = router.claim(request.request_id);
        if request.payload.capture {
            router.captures.write(InspectSnapshotCaptureRequest {
                correlation_id,
                label: request.payload.label.clone(),
            });
        } else {
            router
                .lists
                .write(InspectSnapshotsListRequest { correlation_id });
        }
    }
    for request in diffs.read() {
        let correlation_id = router.claim(request.request_id);
        router.diffs.write(InspectDiffPrepareRequest {
            correlation_id,
            before_id: request.payload.before.clone(),
            live: request.payload.after.is_none(),
            after_id: request.payload.after.clone(),
        });
    }
}

fn route_trace_queries(
    mut traces: MessageReader<ToolQueryMessage<AgentInspectTrace>>,
    mut router: ProbeRouter,
) {
    for request in traces.read() {
        let args = &request.payload;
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
                search: args.search.clone(),
                entity: args.entity,
                from_seq: args.from_seq,
                to_seq: args.to_seq,
                limit: args.limit,
            },
        });
    }
}
