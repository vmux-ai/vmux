use bevy::prelude::*;
use vmux_api::protocol::AgentRequestId;
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::WorldInspectQuery;
use vmux_tool::{ToolDispatchSet, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet};

mod answer;
mod dispatch;

pub(super) struct InspectToolPlugin;

impl Plugin for InspectToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_message::<InspectRuntimesQuery>()
            .add_message::<InspectGraphQuery>()
            .add_message::<InspectWorldQuery>()
            .add_message::<InspectEntityQuery>()
            .add_message::<InspectSnapshotQuery>()
            .add_message::<InspectDiffQuery>()
            .add_systems(
                Update,
                (
                    dispatch::runtimes,
                    dispatch::graph,
                    dispatch::world,
                    dispatch::entity,
                    dispatch::snapshot,
                    dispatch::diff,
                )
                    .in_set(ToolDispatchSet),
            )
            .add_systems(Update, dispatch::route_queries.in_set(ToolQueryRouteSet))
            .add_systems(
                Update,
                (
                    answer::runtimes,
                    answer::graph,
                    answer::world,
                    answer::entity,
                    answer::snapshot,
                    answer::diff,
                )
                    .after(ToolQueryRouteSet),
            );
    }
}

#[derive(Message, Clone)]
pub(super) struct InspectRuntimesQuery {
    pub(super) request_id: AgentRequestId,
}

#[derive(Message, Clone)]
pub(super) struct InspectGraphQuery {
    pub(super) request_id: AgentRequestId,
}

#[derive(Message, Clone)]
pub(super) struct InspectWorldQuery {
    pub(super) request_id: AgentRequestId,
    pub(super) query: WorldInspectQuery,
}

#[derive(Message, Clone)]
pub(super) struct InspectEntityQuery {
    pub(super) request_id: AgentRequestId,
    pub(super) entity: Option<u64>,
    pub(super) resource: Option<String>,
}

#[derive(Message, Clone)]
pub(super) struct InspectSnapshotQuery {
    pub(super) request_id: AgentRequestId,
    pub(super) capture: bool,
    pub(super) label: Option<String>,
}

#[derive(Message, Clone)]
pub(super) struct InspectDiffQuery {
    pub(super) request_id: AgentRequestId,
    pub(super) before: String,
    pub(super) after: Option<String>,
}
