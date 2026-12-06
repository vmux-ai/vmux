use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::inspect::WorldInspectQuery;
use vmux_api::protocol::{AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::{
    InspectDiffPrepareRequest, InspectEntityRequest, InspectGraphRequest, InspectResourceRequest,
    InspectRuntimesRequest, InspectSnapshotCaptureRequest, InspectSnapshotsListRequest,
    InspectWorldRequest,
};
use vmux_tool::{
    AddedTool, ToolDispatchSet, ToolQuery, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet,
};

use super::{PendingToolReply, ToolCorrelationSeq};

pub(super) struct ToolDispatchPlugin;

impl Plugin for ToolDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (runtimes, graph, world, entity, snapshot, diff).in_set(ToolDispatchSet),
        )
        .add_systems(
            Update,
            (route_world_queries, route_snapshot_queries).in_set(ToolQueryRouteSet),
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

#[derive(SystemParam)]
pub(super) struct ProbeRouter<'w, 's> {
    handled: MessageWriter<'w, ToolQueryHandled>,
    seq: ResMut<'w, ToolCorrelationSeq>,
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
}

impl ProbeRouter<'_, '_> {
    fn claim(&mut self, request_id: AgentRequestId) -> u64 {
        let correlation_id = self.seq.next();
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
