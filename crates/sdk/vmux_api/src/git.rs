#[vmux_api::contract(Copy, Eq)]
pub enum GitCatalog {
    LocalBranches,
    RemoteBranches,
    Tags,
    Commits,
    Stashes,
}

#[vmux_api::contract(Eq)]
pub struct StyledSpan {
    pub text: String,
    pub light_fg: [u8; 3],
    pub dark_fg: [u8; 3],
    pub bold: bool,
    pub italic: bool,
}

#[vmux_api::contract(Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub hunk: Option<u32>,
    pub spans: Vec<StyledSpan>,
}

impl DiffLine {
    pub fn file_path(&self) -> Option<&str> {
        if self.kind != DiffKind::Hunk || self.hunk.is_some() {
            return None;
        }
        let text = self.spans.first()?.text.as_str();
        (!text.starts_with("@@")).then_some(text)
    }
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum FileStatus {
    #[default]
    Clean,
    Modified,
    Staged,
    StagedModified,
    Untracked,
    Deleted,
    Conflicted,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum DiffKind {
    #[default]
    Context,
    Add,
    Remove,
    Hunk,
    Staged,
}

#[vmux_api::contract(Eq)]
pub struct GitFileStatus {
    pub path: String,
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub has_upstream: bool,
    pub file_status: FileStatus,
    pub staged_count: u32,
    pub repo_root: String,
}

#[vmux_api::contract(Copy, Eq)]
pub enum GitLineStatus {
    Added,
    Modified,
    Deleted,
    Staged,
}

#[vmux_api::contract(Copy, Eq)]
pub struct GitLineMarker {
    pub line: u32,
    pub status: GitLineStatus,
}

#[vmux_api::contract(Eq)]
pub struct GitDiffViewport {
    pub generation: u64,
    pub revision: u64,
    pub first_line: u32,
    pub total_lines: u32,
    pub has_more: bool,
    pub lines: Vec<DiffLine>,
    pub markers: Vec<GitLineMarker>,
    pub error: String,
}

impl GitDiffViewport {
    pub fn can_append(&self, next: &Self) -> bool {
        let loaded = self
            .first_line
            .saturating_add(u32::try_from(self.lines.len()).unwrap_or(u32::MAX));
        self.generation == next.generation && next.first_line == loaded
    }

    pub fn append(&mut self, next: &Self) -> bool {
        if !self.can_append(next) {
            return false;
        }
        self.revision = next.revision;
        self.total_lines = next.total_lines;
        self.has_more = next.has_more;
        self.lines.extend(next.lines.clone());
        self.markers.extend(next.markers.clone());
        self.markers.sort_by_key(|marker| marker.line);
        self.markers.dedup();
        self.error.clone_from(&next.error);
        true
    }
}

#[vmux_api::contract(Copy, Eq)]
pub enum GitDiffRow {
    Line(u32),
    Gap {
        start: u32,
        end: u32,
        reveal_start: u32,
        reveal_end: u32,
    },
}

impl GitDiffRow {
    pub fn start(self) -> u32 {
        match self {
            Self::Line(index) => index,
            Self::Gap { start, .. } => start,
        }
    }

    pub fn end(self) -> u32 {
        match self {
            Self::Line(index) => index.saturating_add(1),
            Self::Gap { end, .. } => end,
        }
    }
}

#[vmux_api::contract(Eq)]
pub struct GitOperationResult {
    pub operation: String,
    pub ok: bool,
    pub message: String,
}

#[vmux_api::contract(Eq, Default)]
pub struct FileGitBranch {
    pub name: String,
    pub checkout: String,
}

#[vmux_api::contract(Eq, Default)]
pub struct FileGitState {
    pub path: String,
    pub repo_root: String,
    pub has_diff: bool,
    pub branch: String,
    pub branches: Vec<FileGitBranch>,
    pub branches_loading: bool,
    pub branches_loaded: bool,
    pub ahead: u32,
    pub behind: u32,
    pub staged_count: u32,
    pub commit_message: String,
    pub commit_pending: String,
    pub message: String,
    pub result: Option<GitOperationResult>,
    pub result_sequence: u64,
    pub refresh_revision: u64,
    pub diff_viewport: Option<GitDiffViewport>,
    pub diff_rows: Vec<GitDiffRow>,
    pub diff_loading: bool,
}

#[vmux_api::contract(Eq)]
pub struct GitOperationError {
    pub message: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct GitDiffRevealRequest {
    pub generation: u64,
    pub revision: u64,
    pub start: u32,
    pub end: u32,
}

impl GitDiffRevealRequest {
    pub const CHUNK: u32 = 20;
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct GitDiffNextRequest {
    pub generation: u64,
    pub revision: u64,
}

#[vmux_api::ui_event(Eq)]
pub struct GitDiffSeekRequest {
    pub generation: u64,
    pub revision: u64,
    pub path: String,
}

#[vmux_api::ui_event]
pub struct GitDiffRetryRequest;

#[vmux_api::ui_event(Eq)]
pub struct GitPushRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct GitHunkRequest {
    pub repo_root: String,
    pub path: String,
    pub path_bytes: Vec<u8>,
    pub hunk: u32,
    pub accept: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct GitReviewDraftComment {
    pub id: u64,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct GitReviewRemoteComment {
    pub id: u64,
    pub author: String,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub body: String,
    pub url: String,
    pub created_at: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct GitReviewUiState {
    pub open: bool,
    pub pr_number: String,
    pub pr_title: String,
    pub pr_url: String,
    pub pr_state: String,
    pub event: String,
    pub summary: String,
    pub comments: Vec<GitReviewDraftComment>,
    pub remote_comments: Vec<GitReviewRemoteComment>,
    pub syncing: bool,
    pub submitting: bool,
    pub status: String,
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_line_round_trips() {
        let line = DiffLine {
            kind: DiffKind::Add,
            old_no: None,
            new_no: Some(7),
            hunk: Some(2),
            spans: vec![StyledSpan {
                text: "x".into(),
                light_fg: [1, 2, 3],
                dark_fg: [4, 5, 6],
                bold: false,
                italic: false,
            }],
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&line).unwrap();
        let back: DiffLine = rkyv::from_bytes::<DiffLine, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(back, line);
    }
}
