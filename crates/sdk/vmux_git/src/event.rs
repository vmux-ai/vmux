use std::fmt::Write;
#[cfg(any(feature = "ui", test))]
use std::path::Path;

pub use vmux_api::git::{
    DiffKind, DiffLine, FileGitBranch, FileGitState, FileStatus, GitCatalog, GitDiffRow,
    GitDiffViewport, GitFileStatus, GitLineMarker, GitLineStatus, GitOperationError,
    GitOperationResult, StyledSpan,
};
use vmux_api::input::KeyModifiers;
pub use vmux_api::page_location::PageLocationUiState;

use crate::state::{BranchCollection, BranchPrompt, Panel};

#[vmux_api::ui_event(Eq)]
pub struct KeyRequest {
    pub key: String,
    pub code: String,
    pub modifiers: KeyModifiers,
    pub repeat: bool,
}

impl KeyRequest {
    pub fn captures_browser_default(&self, repository_loaded: bool) -> bool {
        if self.navigation_key() {
            return repository_loaded;
        }
        if self.repeat || self.modifiers.ctrl || self.modifiers.alt || self.modifiers.super_key {
            return false;
        }
        if self.key == "?" || self.key == "Tab" || Panel::from_key(&self.key).is_some() {
            return true;
        }
        if !repository_loaded {
            return false;
        }
        matches!(
            self.key.as_str(),
            "e" | "u"
                | "Enter"
                | "a"
                | "s"
                | "A"
                | " "
                | "Space"
                | "x"
                | "c"
                | "r"
                | "M"
                | "f"
                | "n"
                | "d"
                | "C"
                | "V"
                | "t"
                | "g"
        )
    }

    fn navigation_key(&self) -> bool {
        if self.modifiers.alt || self.modifiers.super_key || self.modifiers.shift {
            return false;
        }
        if self.modifiers.ctrl {
            return matches!(self.code.as_str(), "KeyN" | "KeyJ" | "KeyP" | "KeyK");
        }
        matches!(self.code.as_str(), "ArrowDown" | "ArrowUp")
            || matches!(self.key.as_str(), "j" | "k")
    }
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

impl DiffRevealRequest {
    pub const CHUNK: u32 = 20;
}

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

#[vmux_api::ui_event(Eq)]
pub struct RepositoryRequest {
    pub path: String,
    pub label: String,
    pub branch: String,
    pub commit: String,
    pub request_id: u64,
}

impl RepositoryRequest {
    pub fn at(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            label: String::new(),
            branch: String::new(),
            commit: String::new(),
            request_id: 0,
        }
    }

    pub fn project(path: String, label: String, branch: String) -> Self {
        Self {
            path,
            label,
            branch,
            commit: String::new(),
            request_id: 0,
        }
    }

    pub fn with_commit(mut self, commit: Option<String>) -> Self {
        self.commit = commit.unwrap_or_default();
        self
    }
}
#[vmux_api::ui_event(Eq)]
pub struct RepositoryPickerRequest {
    pub path: String,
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

#[vmux_api::contract(Eq)]
pub struct FileEntry {
    pub path: String,
    pub path_bytes: Vec<u8>,
    pub previous_path: Option<String>,
    pub previous_path_bytes: Option<Vec<u8>>,
    pub status: FileStatus,
    pub staged: bool,
    pub unstaged: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub enum PathChange {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
}

#[vmux_api::contract(Eq)]
pub struct BranchFileEntry {
    pub path: String,
    pub path_bytes: Vec<u8>,
    pub previous_path: Option<String>,
    pub previous_path_bytes: Option<Vec<u8>>,
    pub change: PathChange,
}

impl BranchFileEntry {
    pub fn row_id(&self) -> String {
        let mut id = String::from("git-branch-file-row-");
        for byte in &self.path_bytes {
            let _ = write!(id, "{byte:02x}");
        }
        id
    }
}

impl FileEntry {
    pub fn can_discard(&self) -> bool {
        self.unstaged && self.status != FileStatus::Untracked
    }
}

#[vmux_api::contract(Eq)]
pub struct CommitEntry {
    pub sha: String,
    pub short_sha: String,
    pub author: String,
    pub date: String,
    pub summary: String,
    pub body: String,
    pub references: String,
}

#[vmux_api::contract(Eq)]
pub struct BranchEntry {
    pub name: String,
    pub current: bool,
    pub upstream: String,
    pub checkout: String,
    pub short_sha: String,
    pub ahead: u32,
    pub behind: u32,
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

#[vmux_api::contract(Eq)]
pub struct TagEntry {
    pub name: String,
    pub short_sha: String,
    pub date: String,
    pub message: String,
}

#[vmux_api::contract(Eq)]
pub struct StashEntry {
    pub index: u32,
    pub reference: String,
    pub message: String,
}

#[vmux_api::contract(Eq)]
pub struct RepositorySnapshot {
    pub path: String,
    pub repo_root: String,
    pub repo_name: String,
    pub is_worktree: bool,
    pub branch: String,
    pub base_ref: String,
    pub upstream: String,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileEntry>,
    pub commits: Vec<CommitEntry>,
    pub branches: Vec<BranchEntry>,
    pub remote_branches: Vec<BranchEntry>,
    pub tags: Vec<TagEntry>,
    pub stashes: Vec<StashEntry>,
}

#[vmux_api::contract(Default, Eq)]
pub struct RepositorySummary {
    pub root: String,
    pub name: String,
    pub branch: String,
    pub changed_files: u32,
    pub ahead: u32,
    pub behind: u32,
}

#[vmux_api::contract(Default, Eq)]
pub struct RepositorySummaryResult {
    pub root: String,
    pub summary: Option<RepositorySummary>,
    pub loading: bool,
    pub error: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct RepositorySummaryUiState {
    pub repositories: Vec<RepositorySummaryResult>,
}

#[vmux_api::ui_event(Eq)]
pub struct RepositorySummaryRequest {
    pub roots: Vec<String>,
}

#[cfg(any(feature = "ui", test))]
impl RepositorySnapshot {
    pub(crate) fn loading(request: &RepositoryRequest) -> Self {
        let repo_name = if request.label.trim().is_empty() {
            Path::new(&request.path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| request.path.clone())
        } else {
            request.label.clone()
        };
        Self {
            path: request.path.clone(),
            repo_root: request.path.clone(),
            repo_name,
            is_worktree: false,
            branch: request.branch.clone(),
            base_ref: String::new(),
            upstream: String::new(),
            ahead: 0,
            behind: 0,
            files: Vec::new(),
            commits: Vec::new(),
            branches: Vec::new(),
            remote_branches: Vec::new(),
            tags: Vec::new(),
            stashes: Vec::new(),
        }
    }

    #[cfg(feature = "ui")]
    pub(crate) fn catalog_len(&self, catalog: GitCatalog) -> usize {
        match catalog {
            GitCatalog::LocalBranches => self.branches.len(),
            GitCatalog::RemoteBranches => self.remote_branches.len(),
            GitCatalog::Tags => self.tags.len(),
            GitCatalog::Commits => self.commits.len(),
            GitCatalog::Stashes => self.stashes.len(),
        }
    }
}

#[vmux_api::ui_event_variants(Eq, shared(repo_root: String))]
pub enum Operation {
    Amend,
    CheckoutCommit { commit: String },
    CherryPick { commit: String },
    CreateBranch { branch: String, start_point: String },
    DeleteBranch { branch: String },
    FastForward { branch: String },
    Merge { branch: String },
    Rebase { branch: String },
    Revert { commit: String },
    StashDrop { reference: String },
    StashPop { reference: String },
    StashPush,
}
