pub use vmux_api::layout::{TabBoundary, TabBoundaryState, WorkspaceBranch};
pub use vmux_api::session::ActiveTask;
use vmux_ecs::PageMetadata;

use super::{StackNode, StackRow};

#[vmux_api::contract(Default)]
pub struct ActiveSessionState {
    pub session: Option<ActiveSession>,
}

#[vmux_api::contract]
pub struct ActiveSession {
    pub page: StackNode,
    #[serde(default)]
    pub task: Option<ActiveTask>,
    pub agent: Option<vmux_contract::event::team::TeamMemberRow>,
    pub project: Option<ActiveWorkspaceProject>,
    pub boundary: Option<TabBoundary>,
    pub pane_id: u64,
}

#[vmux_api::contract]
pub struct ActiveWorkspaceProject {
    pub root: vmux_contract::event::ProjectRow,
    pub children: Vec<vmux_contract::event::ProjectRow>,
    pub choices: Vec<vmux_contract::event::ProjectRow>,
    pub project_dir: String,
    pub branch: String,
    pub branches: Vec<WorkspaceBranch>,
    #[serde(default)]
    pub expanded: bool,
}

#[vmux_api::contract(Default)]
pub struct HeaderState {
    #[serde(default)]
    pub address: Option<vmux_api::address::PageAddress>,
    pub active: Option<StackRow>,
    pub metadata: Option<PageMetadata>,
    pub bookmarked: bool,
    pub pinned_uuid: Option<String>,
    pub user: Option<vmux_contract::event::team::TeamMemberRow>,
    pub profiles: Vec<vmux_contract::event::team::ProfileRow>,
    pub agents: Vec<vmux_contract::event::team::TeamMemberRow>,
    #[serde(default)]
    pub workflows: Vec<vmux_api::workflow::WorkflowRow>,
    #[serde(default)]
    pub active_workflow: Option<vmux_api::workflow::ActiveWorkflowRunRow>,
    #[serde(default)]
    pub privacy_masked: bool,
}
