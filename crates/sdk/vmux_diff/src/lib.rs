pub use git_path::GitDiffPath;
pub use hunk::{DiffHunk, HunkRange};
pub use line::{ChangeKind, DiffStats, LineChange, LineDiff};
pub use side_by_side::{SideBySideDiff, SideBySideKind, SideBySideRow};
pub use unified::{PatchSplit, UnifiedDiff, UnifiedDiffLine, UnifiedLineKind};
pub use word::{InlineDiff, InlineSpan, WordDiff, WordSpan};

mod git_path;
mod hunk;
mod line;
mod side_by_side;
mod unified;
mod word;
