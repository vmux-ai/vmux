use bevy_ecs::prelude::Component;
use vmux_api::{FileDirEntry, ProjectRow};

use crate::event::GitCatalog;

#[vmux_api::contract(Copy, Eq, Default)]
pub enum Panel {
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

impl Panel {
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
pub enum BranchCollection {
    #[default]
    Local,
    Remote,
    Tags,
}

#[vmux_api::contract(Eq)]
pub struct BranchCheckout {
    pub branch: String,
    pub checkout: String,
    pub start_point: String,
}

impl From<BranchCollection> for GitCatalog {
    fn from(collection: BranchCollection) -> Self {
        match collection {
            BranchCollection::Local => Self::LocalBranches,
            BranchCollection::Remote => Self::RemoteBranches,
            BranchCollection::Tags => Self::Tags,
        }
    }
}

#[vmux_api::contract(Eq)]
pub enum BranchPrompt {
    Create { base: String },
    Delete { branch: String },
}

#[vmux_api::contract(Default, Eq)]
pub struct OperationEligibility {
    pub stage_all: bool,
    pub stash: bool,
    pub amend: bool,
    pub toggle_stage: bool,
    pub discard: bool,
    pub commit: bool,
    pub push: bool,
    pub checkout_branch: bool,
    pub branch_checkout: Option<BranchCheckout>,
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
pub struct PageControllerState {
    pub selected_path: String,
    pub selected_path_bytes: Vec<u8>,
    pub selected_abs_path: String,
    pub selected_commit: String,
    pub selected_branch: String,
    pub selected_branch_path: String,
    pub selected_branch_path_bytes: Vec<u8>,
    pub branch_collection: BranchCollection,
    pub selected_branch_collection: BranchCollection,
    pub selected_stash: String,
    pub confirm_discard: Vec<u8>,
    pub focused_panel: Panel,
    pub shortcut_help_visible: bool,
    pub branch_prompt: Option<BranchPrompt>,
    pub branch_draft: String,
    pub commit_message: String,
    pub commit_pending: String,
    pub operations: OperationEligibility,
}

impl PageControllerState {
    pub fn for_repository(branch: String) -> Self {
        Self {
            selected_branch: branch,
            selected_branch_collection: BranchCollection::Local,
            ..Default::default()
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct SelectionReveal {
    pub id: String,
    pub revision: u64,
}

#[vmux_api::contract]
pub struct PageContext {
    pub working_directory: String,
    pub page_url: String,
}

#[vmux_api::contract]
pub struct RepositoryPicked {
    pub path: String,
}

#[vmux_api::contract]
pub struct WorkspaceChanged {
    pub path: String,
    pub branch: String,
    pub error: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct Projects {
    pub rows: Vec<ProjectRow>,
}

#[vmux_api::contract]
pub struct CommandLogEntry {
    pub operation: String,
    pub message: String,
    pub ok: bool,
}

#[vmux_api::contract(Eq)]
pub struct DirectoryState {
    pub path: String,
    pub parent_entries: Vec<FileDirEntry>,
    pub entries: Vec<FileDirEntry>,
    pub children: Option<Vec<FileDirEntry>>,
    pub selected: u32,
    pub show_hidden: bool,
}

impl Default for DirectoryState {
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
