use vmux_ecs::PageMetadata;

use super::{StackNode, StackRow};

#[vmux_api::contract(Default)]
pub struct TabBoundary {
    pub effective_dir: String,
    pub project_dir: String,
    pub source: String,
    pub repository: String,
    pub is_git_repo: bool,
    pub is_worktree: bool,
    pub branch: String,
    pub base_ref: String,
    pub uncommitted: u32,
    pub ahead: u32,
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
    pub pane_count: u32,
}

#[vmux_api::contract(Default)]
pub struct TabBoundaryState {
    pub boundary: Option<TabBoundary>,
    pub projects: Vec<vmux_ecs::event::ProjectRow>,
    #[serde(default)]
    pub branches: Vec<WorkspaceBranch>,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorkspaceBranch {
    pub branch: String,
    pub checkout: String,
    pub label: String,
}

#[vmux_api::contract(Default)]
pub struct ActiveSessionState {
    pub session: Option<ActiveSession>,
}

#[vmux_api::contract]
pub struct ActiveSession {
    pub page: StackNode,
    #[serde(default)]
    pub task: Option<ActiveTask>,
    pub agent: Option<vmux_ecs::event::team::TeamMemberRow>,
    pub project: Option<ActiveWorkspaceProject>,
    pub boundary: Option<TabBoundary>,
    pub pane_id: u64,
}

#[vmux_api::contract(Default, Eq)]
pub struct ActiveTask {
    pub name: String,
    pub description: String,
    pub stage: String,
    pub stage_name: String,
    pub runtime: String,
}

#[vmux_api::contract]
pub struct ActiveWorkspaceProject {
    pub root: vmux_ecs::event::ProjectRow,
    pub children: Vec<vmux_ecs::event::ProjectRow>,
    pub choices: Vec<vmux_ecs::event::ProjectRow>,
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
    pub user: Option<vmux_ecs::event::team::TeamMemberRow>,
    pub profiles: Vec<vmux_ecs::event::team::ProfileRow>,
    pub agents: Vec<vmux_ecs::event::team::TeamMemberRow>,
    #[serde(default)]
    pub workflows: Vec<vmux_api::workflow::WorkflowRow>,
    #[serde(default)]
    pub active_workflow: Option<vmux_api::workflow::ActiveWorkflowRunRow>,
    #[serde(default)]
    pub privacy_masked: bool,
}
