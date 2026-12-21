use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentRequestId;

mod answer;
#[cfg(test)]
pub(super) mod dispatch;
#[cfg(not(test))]
mod dispatch;

pub(super) struct InspectToolPlugin;

impl Plugin for InspectToolPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<super::InspectCorrelationSeq>()
            .add_plugins((dispatch::ToolDispatchPlugin, answer::ToolAnswerPlugin));
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct PendingToolReply {
    pub(super) correlation_id: u64,
    pub(super) request_id: AgentRequestId,
}
