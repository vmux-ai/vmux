use bevy_app::prelude::*;
use vmux_contract::agent::AgentContinuationRequest;
use vmux_transport::ServiceRequest;

pub(super) use candidates::{ExistingWorktreeCandidate, ExistingWorktreeCandidates};
pub(crate) use selection::PendingWorkspacePicker;
use selection::WorkspaceSelectionPlugin;
pub use vmux_contract::space::{PendingProject, RepositoryNeedsWorktree};

mod candidates;
mod selection;
#[cfg(test)]
mod tests;

pub(super) struct WorkspaceAgentPlugin;

impl Plugin for WorkspaceAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_message::<AgentContinuationRequest>()
            .add_plugins(WorkspaceSelectionPlugin);
    }
}
