use bevy::prelude::*;
use vmux_api::protocol::AgentRequestId;
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::InspectProbeUpdateSet;
use vmux_tool::{ToolDispatchSet, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet};

mod answer;
mod dispatch;

pub(super) struct InspectToolPlugin;

impl Plugin for InspectToolPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ToolCorrelationSeq>()
            .add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .configure_sets(Update, ToolQueryRouteSet.before(InspectProbeUpdateSet))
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
            .add_systems(
                Update,
                (
                    dispatch::route_world_queries,
                    dispatch::route_snapshot_queries,
                )
                    .in_set(ToolQueryRouteSet),
            )
            .add_systems(
                Update,
                (
                    answer::runtimes,
                    answer::graph,
                    answer::world,
                    answer::entity,
                    answer::resource,
                    answer::snapshot_capture,
                    answer::snapshot_list,
                    answer::diff,
                )
                    .after(InspectProbeUpdateSet),
            );
    }
}

#[derive(Resource, Default)]
pub(super) struct ToolCorrelationSeq(u64);

impl ToolCorrelationSeq {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct PendingToolReply {
    pub(super) correlation_id: u64,
    pub(super) request_id: AgentRequestId,
}
