use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::Deserialize;
use vmux_api::inspect::{TraceBoundary, TraceQuery, WorldInspectQuery};
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
};
use vmux_ecs::ToolCallSet;
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::{
    InspectDiffPrepareRequest, InspectEntityRequest, InspectGraphRequest, InspectResourceRequest,
    InspectRuntimesRequest, InspectSnapshotCaptureRequest, InspectSnapshotsListRequest,
    InspectTraceControlRequest, InspectTraceQueryRequest, InspectWorldRequest,
};
use vmux_tool::{AddedTool, ToolInputPlugin, ToolQuery, ToolQueryMessage, ToolQueryPlugin};

use super::super::InspectCorrelationSeq;
use super::PendingToolReply;

pub(super) struct ToolDispatchPlugin;

impl Plugin for ToolDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<InspectRuntimesTool>::default(),
            ToolInputPlugin::<InspectGraphTool>::default(),
            ToolInputPlugin::<InspectWorldTool>::default(),
            ToolInputPlugin::<InspectEntityTool>::default(),
            ToolInputPlugin::<InspectSnapshotTool>::default(),
            ToolInputPlugin::<InspectDiffTool>::default(),
            ToolInputPlugin::<InspectTraceTool>::default(),
            ToolQueryPlugin::<AgentInspectRuntimes>::default(),
            ToolQueryPlugin::<AgentInspectGraph>::default(),
            ToolQueryPlugin::<AgentInspectWorld>::default(),
            ToolQueryPlugin::<AgentInspectEntity>::default(),
            ToolQueryPlugin::<AgentInspectSnapshot>::default(),
            ToolQueryPlugin::<AgentInspectDiff>::default(),
            ToolQueryPlugin::<AgentInspectTrace>::default(),
        ))
        .add_systems(
            Update,
            (runtimes, graph, world, entity, snapshot, diff, trace).in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            PostUpdate,
            (
                route_runtimes_query,
                route_graph_query,
                route_world_query,
                route_entity_query,
                route_snapshot_query,
                route_diff_query,
                route_trace_query,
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
struct ToolReplyClaimer<'w, 's> {
    seq: ResMut<'w, InspectCorrelationSeq>,
    commands: Commands<'w, 's>,
}

impl ToolReplyClaimer<'_, '_> {
    fn claim(&mut self, request_id: AgentRequestId) -> u64 {
        self.seq.0 = self.seq.0.wrapping_add(1);
        let correlation_id = self.seq.0;
        self.commands.spawn(PendingToolReply {
            correlation_id,
            request_id,
        });
        correlation_id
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

fn route_runtimes_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectRuntimes>>,
    mut claimer: ToolReplyClaimer,
    mut runtimes: MessageWriter<InspectRuntimesRequest>,
) {
    for request in requests.read() {
        let correlation_id = claimer.claim(request.request_id);
        runtimes.write(InspectRuntimesRequest { correlation_id });
    }
}

fn route_graph_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectGraph>>,
    mut claimer: ToolReplyClaimer,
    mut graphs: MessageWriter<InspectGraphRequest>,
) {
    for request in requests.read() {
        let correlation_id = claimer.claim(request.request_id);
        graphs.write(InspectGraphRequest { correlation_id });
    }
}

fn route_world_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectWorld>>,
    mut claimer: ToolReplyClaimer,
    mut worlds: MessageWriter<InspectWorldRequest>,
) {
    for request in requests.read() {
        let correlation_id = claimer.claim(request.request_id);
        worlds.write(InspectWorldRequest {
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
}

fn route_entity_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectEntity>>,
    mut claimer: ToolReplyClaimer,
    mut entities: MessageWriter<InspectEntityRequest>,
    mut resources: MessageWriter<InspectResourceRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in requests.read() {
        if let Some(entity) = request.payload.entity {
            let correlation_id = claimer.claim(request.request_id);
            entities.write(InspectEntityRequest {
                correlation_id,
                entity,
            });
        } else if let Some(name) = &request.payload.resource {
            let correlation_id = claimer.claim(request.request_id);
            resources.write(InspectResourceRequest {
                correlation_id,
                name: name.clone(),
            });
        } else {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request.request_id,
                    Err("inspect_entity requires either entity or resource".to_string()),
                ),
            )));
        }
    }
}

fn route_snapshot_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectSnapshot>>,
    mut claimer: ToolReplyClaimer,
    mut captures: MessageWriter<InspectSnapshotCaptureRequest>,
    mut lists: MessageWriter<InspectSnapshotsListRequest>,
) {
    for request in requests.read() {
        let correlation_id = claimer.claim(request.request_id);
        if request.payload.capture {
            captures.write(InspectSnapshotCaptureRequest {
                correlation_id,
                label: request.payload.label.clone(),
            });
        } else {
            lists.write(InspectSnapshotsListRequest { correlation_id });
        }
    }
}

fn route_diff_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectDiff>>,
    mut claimer: ToolReplyClaimer,
    mut diffs: MessageWriter<InspectDiffPrepareRequest>,
) {
    for request in requests.read() {
        let correlation_id = claimer.claim(request.request_id);
        diffs.write(InspectDiffPrepareRequest {
            correlation_id,
            before_id: request.payload.before.clone(),
            live: request.payload.after.is_none(),
            after_id: request.payload.after.clone(),
        });
    }
}

fn route_trace_query(
    mut requests: MessageReader<ToolQueryMessage<AgentInspectTrace>>,
    mut claimer: ToolReplyClaimer,
    mut trace_controls: MessageWriter<InspectTraceControlRequest>,
    mut trace_queries: MessageWriter<InspectTraceQueryRequest>,
) {
    for request in requests.read() {
        let args = &request.payload;
        if args.recording.is_some() || args.clear {
            trace_controls.write(InspectTraceControlRequest {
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
        let correlation_id = claimer.claim(request.request_id);
        trace_queries.write(InspectTraceQueryRequest {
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
