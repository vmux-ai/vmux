use vmux_api::git::GitCatalog;
use vmux_api::input::KeyModifiers;
use vmux_git::state::{BranchCollection, BranchPrompt, Panel};

#[vmux_api::ui_event(Eq)]
pub struct KeyRequest {
    pub key: String,
    pub code: String,
    pub modifiers: KeyModifiers,
    pub repeat: bool,
}

#[vmux_api::ui_event(Eq)]
pub struct PanelSelectRequest {
    pub panel: Panel,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct ShortcutHelpRequest {
    pub visible: bool,
}

#[vmux_api::ui_event]
pub struct FileGitBranchesRequest;

#[vmux_api::ui_event(Eq)]
pub struct FileSelectRequest {
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event(Eq)]
pub struct BranchFileSelectRequest {
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event]
pub struct BranchFilesNextRequest;

#[vmux_api::ui_event]
pub struct BranchFilesRetryRequest;

#[vmux_api::ui_event(Copy, Eq)]
pub struct CatalogNextRequest {
    pub catalog: GitCatalog,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct CatalogRetryRequest {
    pub catalog: GitCatalog,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct DiffRevealRequest {
    pub generation: u64,
    pub revision: u64,
    pub start: u32,
    pub end: u32,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct DiffNextRequest {
    pub generation: u64,
    pub revision: u64,
}

#[vmux_api::ui_event(Eq)]
pub struct DiffSeekRequest {
    pub generation: u64,
    pub revision: u64,
    pub path: String,
}

#[vmux_api::ui_event]
pub struct DiffRetryRequest;

#[vmux_api::ui_event(Eq)]
pub struct BranchCollectionSelectRequest {
    pub collection: BranchCollection,
}

#[vmux_api::ui_event(Eq)]
pub struct BranchSelectRequest {
    pub reference: String,
}

#[vmux_api::ui_event(Eq)]
pub struct CommitSelectRequest {
    pub commit: String,
}

#[vmux_api::ui_event]
pub struct BranchDiffSelectRequest;

#[vmux_api::ui_event(Eq)]
pub struct StashSelectRequest {
    pub reference: String,
}

#[vmux_api::ui_event(Eq)]
pub struct DiscardFileRequest {
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event(Eq)]
pub struct BranchPromptOpenRequest {
    pub prompt: BranchPrompt,
}

#[vmux_api::ui_event]
pub struct BranchPromptCloseRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct BranchDraftRequest {
    pub draft: String,
}

#[vmux_api::ui_event]
pub struct BranchSubmitRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct CommitDraftRequest {
    pub message: String,
}

#[vmux_api::ui_event]
pub struct CommitSubmitRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct RepositoryRequest {
    pub path: String,
    pub label: String,
    pub branch: String,
    pub commit: String,
    pub request_id: u64,
}

impl From<String> for RepositoryRequest {
    fn from(path: String) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }
}

impl From<&str> for RepositoryRequest {
    fn from(path: &str) -> Self {
        Self::from(path.to_string())
    }
}

#[vmux_api::ui_event(Eq)]
pub struct RepositoryPickerRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct RepositorySummaryRequest {
    pub roots: Vec<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct ConfigEditRequest {
    pub repo_root: String,
}

#[vmux_api::ui_event]
pub struct UpdateCheckRequest;

#[vmux_api::ui_event(Eq)]
pub struct DirectoryOpenRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct DirectorySelectRequest {
    pub index: u32,
}

#[vmux_api::ui_event]
pub struct DirectoryNextRequest;

#[vmux_api::ui_event]
pub struct DirectoryPreviousRequest;

#[vmux_api::ui_event(Eq)]
pub struct DirectoryAscendRequest {
    pub target: String,
}

#[vmux_api::ui_event(Eq)]
pub struct DirectoryDescendRequest {
    pub target: String,
}

#[vmux_api::ui_event]
pub struct DirectoryActivateRequest;

#[vmux_api::ui_event]
pub struct DirectoryParentRequest;

#[vmux_api::ui_event]
pub struct DirectoryToggleHiddenRequest;

#[vmux_api::ui_event(Eq)]
pub struct StageRequest {
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event(Eq)]
pub struct UnstageRequest {
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event(Eq)]
pub struct DiscardRequest {
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
}

#[vmux_api::ui_event(Eq)]
pub struct CommitRequest {
    pub path: String,
    pub message: String,
}

#[vmux_api::ui_event(Eq)]
pub struct FetchRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct PullRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct PushRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct StageAllRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct HunkRequest {
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
    pub hunk: u32,
    pub accept: bool,
}

#[vmux_api::ui_event(Eq)]
pub struct AmendRequest {
    pub repo_root: String,
}

#[vmux_api::ui_event(Eq)]
pub struct CheckoutCommitRequest {
    pub repo_root: String,
    pub commit: String,
}

#[vmux_api::ui_event(Eq)]
pub struct CherryPickRequest {
    pub repo_root: String,
    pub commit: String,
}

#[vmux_api::ui_event(Eq)]
pub struct CreateBranchRequest {
    pub repo_root: String,
    pub branch: String,
    pub start_point: String,
}

#[vmux_api::ui_event(Eq)]
pub struct DeleteBranchRequest {
    pub repo_root: String,
    pub branch: String,
}

#[vmux_api::ui_event(Eq)]
pub struct FastForwardRequest {
    pub repo_root: String,
    pub branch: String,
}

#[vmux_api::ui_event(Eq)]
pub struct MergeRequest {
    pub repo_root: String,
    pub branch: String,
}

#[vmux_api::ui_event(Eq)]
pub struct RebaseRequest {
    pub repo_root: String,
    pub branch: String,
}

#[vmux_api::ui_event(Eq)]
pub struct RevertRequest {
    pub repo_root: String,
    pub commit: String,
}

#[vmux_api::ui_event(Eq)]
pub struct StashDropRequest {
    pub repo_root: String,
    pub reference: String,
}

#[vmux_api::ui_event(Eq)]
pub struct StashPopRequest {
    pub repo_root: String,
    pub reference: String,
}

#[vmux_api::ui_event(Eq)]
pub struct StashPushRequest {
    pub repo_root: String,
}
