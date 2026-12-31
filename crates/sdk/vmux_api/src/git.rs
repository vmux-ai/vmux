use std::ops::Range;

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

impl<'a> From<&'a DiffLine> for Option<&'a str> {
    fn from(line: &'a DiffLine) -> Self {
        if line.kind != DiffKind::Hunk || line.hunk.is_some() {
            return None;
        }
        let text = line.spans.first()?.text.as_str();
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

#[derive(Clone, Copy, Debug)]
pub struct GitDiffAppendCheck<'a>(pub &'a GitDiffViewport, pub &'a GitDiffViewport);

impl From<GitDiffAppendCheck<'_>> for bool {
    fn from(input: GitDiffAppendCheck<'_>) -> Self {
        let GitDiffAppendCheck(current, next) = input;
        let loaded = current
            .first_line
            .saturating_add(u32::try_from(current.lines.len()).unwrap_or(u32::MAX));
        current.generation == next.generation && next.first_line == loaded
    }
}

pub struct GitDiffAppend<'a>(pub &'a mut GitDiffViewport, pub &'a GitDiffViewport);

impl From<GitDiffAppend<'_>> for bool {
    fn from(input: GitDiffAppend<'_>) -> Self {
        let GitDiffAppend(current, next) = input;
        if !Self::from(GitDiffAppendCheck(current, next)) {
            return false;
        }
        current.revision = next.revision;
        current.total_lines = next.total_lines;
        current.has_more = next.has_more;
        current.lines.extend(next.lines.clone());
        current.markers.extend(next.markers.clone());
        current.markers.sort_by_key(|marker| marker.line);
        current.markers.dedup();
        current.error.clone_from(&next.error);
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

impl From<GitDiffRow> for Range<u32> {
    fn from(row: GitDiffRow) -> Self {
        match row {
            GitDiffRow::Line(index) => index..index.saturating_add(1),
            GitDiffRow::Gap { start, end, .. } => start..end,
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

#[cfg(test)]
mod tests {
    use rkyv::rancor;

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
        let bytes = rkyv::to_bytes::<rancor::Error>(&line).unwrap();
        let back: DiffLine = rkyv::from_bytes::<DiffLine, rancor::Error>(&bytes).unwrap();
        assert_eq!(back, line);
    }
}
