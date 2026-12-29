use vmux_api::address::PageAddress;
pub use vmux_api::layout::{TabBoundary, TabBoundaryState, WorkspaceBranch};
pub use vmux_api::session::ActiveTask;
use vmux_api::workflow::{ActiveWorkflowRunRow, WorkflowRow};
use vmux_contract::event::ProjectRow;
use vmux_contract::event::team::{ProfileRow, TeamMemberRow};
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
    pub agent: Option<TeamMemberRow>,
    pub project: Option<ActiveWorkspaceProject>,
    pub boundary: Option<TabBoundary>,
    pub pane_id: u64,
}

#[vmux_api::contract]
pub struct ActiveWorkspaceProject {
    pub root: ProjectRow,
    pub children: Vec<ProjectRow>,
    pub choices: Vec<ProjectRow>,
    pub project_dir: String,
    pub branch: String,
    pub branches: Vec<WorkspaceBranch>,
    #[serde(default)]
    pub expanded: bool,
}

#[vmux_api::contract(Default)]
pub struct HeaderState {
    #[serde(default)]
    pub address: Option<PageAddress>,
    pub active: Option<StackRow>,
    pub metadata: Option<PageMetadata>,
    pub bookmarked: bool,
    pub pinned_uuid: Option<String>,
    pub user: Option<TeamMemberRow>,
    pub profiles: Vec<ProfileRow>,
    pub agents: Vec<TeamMemberRow>,
    #[serde(default)]
    pub workflows: Vec<WorkflowRow>,
    #[serde(default)]
    pub active_workflow: Option<ActiveWorkflowRunRow>,
    #[serde(default)]
    pub privacy_masked: bool,
}
