use std::fmt::Write;
#[cfg(any(feature = "ui", test))]
use std::path::Path;

use bevy_ecs::prelude::{Entity, EntityEvent};
use vmux_api::git::FileStatus;

#[cfg(any(feature = "ui", test))]
use super::RepositoryRequest;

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

impl From<&BranchFileEntry> for String {
    fn from(entry: &BranchFileEntry) -> Self {
        let mut id = Self::from("git-branch-file-row-");
        for byte in &entry.path_bytes {
            let _ = write!(id, "{byte:02x}");
        }
        id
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

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RepositorySummaryRequest {
    #[event_target]
    pub page: Entity,
    pub roots: Vec<String>,
}

#[cfg(any(feature = "ui", test))]
impl From<&RepositoryRequest> for RepositorySnapshot {
    fn from(request: &RepositoryRequest) -> Self {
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
}
