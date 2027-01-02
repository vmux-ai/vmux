use bevy_ecs::prelude::{Entity, EntityEvent};
pub use vmux_api::git::{
    DiffKind, DiffLine, FileGitBranch, FileGitState, FileStatus, GitCatalog, GitDiffRow,
    GitDiffViewport, GitFileStatus, GitLineMarker, GitLineStatus, GitOperationError,
    GitOperationResult, StyledSpan,
};
use vmux_api::input::KeyModifiers;
pub use vmux_api::page_location::PageLocationUiState;

use crate::state::{BranchCollection, BranchPrompt, Panel};

pub use operations::{
    AmendRequest, CheckoutCommitRequest, CherryPickRequest, CreateBranchRequest,
    DeleteBranchRequest, FastForwardRequest, MergeRequest, RebaseRequest, RevertRequest,
    StashDropRequest, StashPopRequest, StashPushRequest,
};
pub use types::{
    BranchEntry, BranchFileEntry, CommitEntry, FileEntry, PathChange, RepositorySnapshot,
    RepositorySummary, RepositorySummaryRequest, RepositorySummaryResult, RepositorySummaryUiState,
    StashEntry, TagEntry,
};

mod operations;
mod types;

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct KeyRequest {
    #[event_target]
    pub page: Entity,
    pub key: String,
    pub code: String,
    pub modifiers: KeyModifiers,
    pub repeat: bool,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelSelectRequest {
    #[event_target]
    pub page: Entity,
    pub panel: Panel,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutHelpRequest {
    #[event_target]
    pub page: Entity,
    pub visible: bool,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileGitBranchesRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct FileSelectRequest {
    #[event_target]
    pub page: Entity,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct BranchFileSelectRequest {
    #[event_target]
    pub page: Entity,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchFilesNextRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchFilesRetryRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogNextRequest {
    #[event_target]
    pub page: Entity,
    pub catalog: GitCatalog,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogRetryRequest {
    #[event_target]
    pub page: Entity,
    pub catalog: GitCatalog,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffRevealRequest {
    #[event_target]
    pub page: Entity,
    pub generation: u64,
    pub revision: u64,
    pub start: u32,
    pub end: u32,
}

impl DiffRevealRequest {
    pub const CHUNK: u32 = 20;
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffNextRequest {
    #[event_target]
    pub page: Entity,
    pub generation: u64,
    pub revision: u64,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DiffSeekRequest {
    #[event_target]
    pub page: Entity,
    pub generation: u64,
    pub revision: u64,
    pub path: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffRetryRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchCollectionSelectRequest {
    #[event_target]
    pub page: Entity,
    pub collection: BranchCollection,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct BranchSelectRequest {
    #[event_target]
    pub page: Entity,
    pub reference: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CommitSelectRequest {
    #[event_target]
    pub page: Entity,
    pub commit: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchDiffSelectRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StashSelectRequest {
    #[event_target]
    pub page: Entity,
    pub reference: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DiscardFileRequest {
    #[event_target]
    pub page: Entity,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct BranchPromptOpenRequest {
    #[event_target]
    pub page: Entity,
    pub prompt: BranchPrompt,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchPromptCloseRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct BranchDraftRequest {
    #[event_target]
    pub page: Entity,
    pub draft: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchSubmitRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CommitDraftRequest {
    #[event_target]
    pub page: Entity,
    pub message: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitSubmitRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RepositoryRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
    pub label: String,
    pub branch: String,
    pub commit: String,
    pub request_id: u64,
}

impl From<(Entity, String)> for RepositoryRequest {
    fn from((page, path): (Entity, String)) -> Self {
        Self {
            page,
            path,
            label: String::new(),
            branch: String::new(),
            commit: String::new(),
            request_id: 0,
        }
    }
}

impl From<(Entity, &str)> for RepositoryRequest {
    fn from((page, path): (Entity, &str)) -> Self {
        Self::from((page, path.to_string()))
    }
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RepositoryPickerRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ConfigEditRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateCheckRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DirectoryOpenRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectorySelectRequest {
    #[event_target]
    pub page: Entity,
    pub index: u32,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryNextRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryPreviousRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DirectoryAscendRequest {
    #[event_target]
    pub page: Entity,
    pub target: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DirectoryDescendRequest {
    #[event_target]
    pub page: Entity,
    pub target: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryActivateRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryParentRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectoryToggleHiddenRequest {
    #[event_target]
    pub page: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StageRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct UnstageRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct DiscardRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CommitRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
    pub message: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct FetchRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct PushRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct StageAllRequest {
    #[event_target]
    pub page: Entity,
    pub path: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct HunkRequest {
    #[event_target]
    pub page: Entity,
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
    pub hunk: u32,
    pub accept: bool,
}
