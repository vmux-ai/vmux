use bevy_ecs::prelude::Component;
use vmux_api::space::ProjectRow;

use crate::event::GitCatalog;

#[vmux_api::contract(Copy, Eq, Default)]
pub enum GitPanel {
    Files,
    #[default]
    Branches,
    Commits,
    Stash,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryPath(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryName(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckedOutBranch(pub String);

impl GitPanel {
    pub fn icon(self) -> vmux_api::BuiltinIcon {
        match self {
            Self::Files => vmux_api::BuiltinIcon::Files,
            Self::Branches => vmux_api::BuiltinIcon::Branch,
            Self::Commits => vmux_api::BuiltinIcon::GitCommit,
            Self::Stash => vmux_api::BuiltinIcon::Archive,
        }
    }

    pub fn route(self) -> &'static str {
        match self {
            Self::Files => "changes",
            Self::Branches => "branch-changes",
            Self::Commits => "commits",
            Self::Stash => "stashes",
        }
    }

    pub fn from_route(route: &str) -> Option<Self> {
        match route {
            "changes" => Some(Self::Files),
            "branch-changes" => Some(Self::Branches),
            "commits" => Some(Self::Commits),
            "stashes" => Some(Self::Stash),
            _ => None,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "0" | "1" => Some(Self::Files),
            "2" => Some(Self::Branches),
            "3" => Some(Self::Commits),
            "4" => Some(Self::Stash),
            _ => None,
        }
    }

    pub fn next(self, reverse: bool) -> Self {
        match (self, reverse) {
            (Self::Files, false) => Self::Branches,
            (Self::Branches, false) => Self::Commits,
            (Self::Commits, false) => Self::Stash,
            (Self::Stash, false) => Self::Files,
            (Self::Files, true) => Self::Stash,
            (Self::Branches, true) => Self::Files,
            (Self::Commits, true) => Self::Branches,
            (Self::Stash, true) => Self::Commits,
        }
    }
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum GitBranchCollection {
    #[default]
    Local,
    Remote,
    Tags,
}

#[vmux_api::contract(Eq)]
pub struct GitBranchCheckout {
    pub branch: String,
    pub checkout: String,
    pub start_point: String,
}

impl From<GitBranchCollection> for GitCatalog {
    fn from(collection: GitBranchCollection) -> Self {
        match collection {
            GitBranchCollection::Local => Self::LocalBranches,
            GitBranchCollection::Remote => Self::RemoteBranches,
            GitBranchCollection::Tags => Self::Tags,
        }
    }
}

#[vmux_api::contract(Eq)]
pub enum GitBranchPrompt {
    Create { base: String },
    Delete { branch: String },
}

#[vmux_api::contract(Default, Eq)]
pub struct GitOperationEligibility {
    pub stage_all: bool,
    pub stash: bool,
    pub amend: bool,
    pub toggle_stage: bool,
    pub discard: bool,
    pub commit: bool,
    pub push: bool,
    pub checkout_branch: bool,
    pub branch_checkout: Option<GitBranchCheckout>,
    pub create_branch: bool,
    pub delete_branch: bool,
    pub rebase: bool,
    pub merge: bool,
    pub fast_forward: bool,
    pub checkout_commit: bool,
    pub cherry_pick: bool,
    pub revert_commit: bool,
    pub stash_pop: bool,
    pub stash_drop: bool,
}

#[derive(Component)]
#[vmux_api::contract(Default, Eq)]
pub struct GitPageControllerState {
    pub selected_path: String,
    pub selected_path_bytes: Vec<u8>,
    pub selected_abs_path: String,
    pub selected_commit: String,
    pub selected_branch: String,
    pub selected_branch_path: String,
    pub selected_branch_path_bytes: Vec<u8>,
    pub branch_collection: GitBranchCollection,
    pub selected_branch_collection: GitBranchCollection,
    pub selected_stash: String,
    pub confirm_discard: Vec<u8>,
    pub focused_panel: GitPanel,
    pub shortcut_help_visible: bool,
    pub branch_prompt: Option<GitBranchPrompt>,
    pub branch_draft: String,
    pub commit_message: String,
    pub commit_pending: String,
    pub operations: GitOperationEligibility,
}

impl GitPageControllerState {
    pub fn for_repository(branch: String) -> Self {
        Self {
            selected_branch: branch,
            selected_branch_collection: GitBranchCollection::Local,
            ..Default::default()
        }
    }

    pub fn reset_for_repository(&mut self, branch: String) {
        *self = Self::for_repository(branch);
    }
}

#[vmux_api::contract(Eq)]
pub struct GitSelectionReveal {
    pub id: String,
    pub revision: u64,
}

#[vmux_api::contract]
pub struct GitPageContext {
    pub working_directory: String,
    pub page_url: String,
}

#[vmux_api::contract]
pub struct GitRepositoryPicked {
    pub path: String,
}

#[vmux_api::contract]
pub struct GitWorkspaceChanged {
    pub path: String,
    pub branch: String,
    pub error: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct GitProjects {
    pub rows: Vec<ProjectRow>,
}

#[vmux_api::contract]
pub struct GitCommandLogEntry {
    pub operation: String,
    pub message: String,
    pub ok: bool,
}

#[vmux_api::contract(Eq)]
pub struct GitDirectoryState {
    pub path: String,
    pub parent_entries: Vec<vmux_ecs::event::FileDirEntry>,
    pub entries: Vec<vmux_ecs::event::FileDirEntry>,
    pub children: Option<Vec<vmux_ecs::event::FileDirEntry>>,
    pub selected: u32,
    pub show_hidden: bool,
}

impl Default for GitDirectoryState {
    fn default() -> Self {
        Self {
            path: String::new(),
            parent_entries: Vec::new(),
            entries: Vec::new(),
            children: None,
            selected: 0,
            show_hidden: true,
        }
    }
}
