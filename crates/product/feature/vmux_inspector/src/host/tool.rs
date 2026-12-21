use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentRequestId;
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::InspectProbeUpdateSet;
use vmux_tool::{ToolQueryHandled, ToolQueryRequest};

mod answer;
#[cfg(test)]
pub(super) mod dispatch;
#[cfg(not(test))]
mod dispatch;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct InspectToolRouteSet;

pub(super) struct InspectToolPlugin;

impl Plugin for InspectToolPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<super::InspectCorrelationSeq>()
            .add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .configure_sets(Update, InspectToolRouteSet.before(InspectProbeUpdateSet))
            .add_plugins((dispatch::ToolDispatchPlugin, answer::ToolAnswerPlugin));
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct PendingToolReply {
    pub(super) correlation_id: u64,
    pub(super) request_id: AgentRequestId,
}
