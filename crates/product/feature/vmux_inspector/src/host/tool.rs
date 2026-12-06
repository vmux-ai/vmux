use bevy::prelude::*;
use vmux_api::protocol::AgentRequestId;
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::InspectProbeUpdateSet;
use vmux_tool::{ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet};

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
            .add_plugins((dispatch::ToolDispatchPlugin, answer::ToolAnswerPlugin));
    }
}

#[derive(Resource, Default)]
pub(super) struct ToolCorrelationSeq(pub(super) u64);

#[derive(Component, Clone, Copy)]
pub(super) struct PendingToolReply {
    pub(super) correlation_id: u64,
    pub(super) request_id: AgentRequestId,
}
