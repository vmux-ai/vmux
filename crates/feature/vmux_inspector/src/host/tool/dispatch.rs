use bevy::prelude::*;
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::protocol::{AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::WorldInspectQuery;
use vmux_tool::{AddedTool, ToolQuery, ToolQueryHandled, ToolQueryRequest};

use super::{
    InspectDiffQuery, InspectEntityQuery, InspectGraphQuery, InspectRuntimesQuery,
    InspectSnapshotQuery, InspectWorldQuery,
};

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
struct AgentInspectSnapshot {
    capture: bool,
    label: Option<String>,
}

#[vmux_api::agent]
struct AgentInspectDiff {
    before: String,
    after: Option<String>,
}

pub(super) fn runtimes(
    mut commands: Commands,
    calls: Query<Entity, AddedTool<InspectRuntimesTool>>,
) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectRuntimes)));
    }
}

pub(super) fn graph(mut commands: Commands, calls: Query<Entity, AddedTool<InspectGraphTool>>) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentInspectGraph)));
    }
}

pub(super) fn world(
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

pub(super) fn entity(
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

pub(super) fn snapshot(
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

pub(super) fn diff(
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

#[allow(clippy::too_many_arguments)]
pub(super) fn route_queries(
    mut queries: MessageReader<ToolQueryRequest>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut runtimes: MessageWriter<InspectRuntimesQuery>,
    mut graphs: MessageWriter<InspectGraphQuery>,
    mut worlds: MessageWriter<InspectWorldQuery>,
    mut entities: MessageWriter<InspectEntityQuery>,
    mut snapshots: MessageWriter<InspectSnapshotQuery>,
    mut diffs: MessageWriter<InspectDiffQuery>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        let id = request.query.id.as_str();
        if id == AgentInspectRuntimes::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectRuntimes>() {
                Ok(Some(_)) => {
                    runtimes.write(InspectRuntimesQuery {
                        request_id: request.request_id,
                    });
                }
                Ok(None) => {}
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        } else if id == AgentInspectGraph::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectGraph>() {
                Ok(Some(_)) => {
                    graphs.write(InspectGraphQuery {
                        request_id: request.request_id,
                    });
                }
                Ok(None) => {}
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        } else if id == AgentInspectWorld::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectWorld>() {
                Ok(Some(args)) => {
                    worlds.write(InspectWorldQuery {
                        request_id: request.request_id,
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
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        } else if id == AgentInspectEntity::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectEntity>() {
                Ok(Some(args)) => {
                    entities.write(InspectEntityQuery {
                        request_id: request.request_id,
                        entity: args.entity,
                        resource: args.resource,
                    });
                }
                Ok(None) => {}
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        } else if id == AgentInspectSnapshot::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectSnapshot>() {
                Ok(Some(args)) => {
                    snapshots.write(InspectSnapshotQuery {
                        request_id: request.request_id,
                        capture: args.capture,
                        label: args.label,
                    });
                }
                Ok(None) => {}
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        } else if id == AgentInspectDiff::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentInspectDiff>() {
                Ok(Some(args)) => {
                    diffs.write(InspectDiffQuery {
                        request_id: request.request_id,
                        before: args.before,
                        after: args.after,
                    });
                }
                Ok(None) => {}
                Err(error) => send_error(&mut service_requests, request.request_id, error),
            }
        }
    }
}

fn send_error(
    service_requests: &mut MessageWriter<ServiceRequest>,
    request_id: AgentRequestId,
    error: String,
) {
    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
        AgentQueryResult::text(request_id, Err(error)),
    )));
}
