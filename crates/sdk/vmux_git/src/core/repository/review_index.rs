use std::collections::HashSet;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::NamedTempFile;
use vmux_diff::{GitDiffPath, HunkRange, PatchSplit};

use crate::core::command::{CommandOutput, GitCommand};
use crate::core::highlight::FileHighlight;
use crate::event::DiffKind;
use crate::platform::IndexPathSpec;

use super::diff_spool::StagedDiffLines;
use super::review_diff::{DiffSource, ReviewDiffDocument, ReviewDiffEntry};
use super::{GitError, ResolvedRepoPath};

#[derive(Default)]
pub(super) struct ReviewDiffIndex {
    pub(super) entries: Vec<ReviewDiffEntry>,
    pub(super) paths: Vec<PathBuf>,
    old_no: u32,
    new_no: u32,
    path: u32,
    saw_hunk: bool,
}

pub(super) struct IndexedDiffLine;

impl From<(&mut ReviewDiffIndex, &str, u64, usize)> for IndexedDiffLine {
    fn from((index, raw, line_offset, len): (&mut ReviewDiffIndex, &str, u64, usize)) -> Self {
        if raw.starts_with("\\ No newline") {
            return Self;
        }
        if let Ok(GitDiffPath(next_path)) = GitDiffPath::try_from(raw) {
            index.saw_hunk = false;
            index.old_no = 0;
            index.new_no = 0;
            index.paths.push(PathBuf::from(next_path));
            index.path = u32::try_from(index.paths.len().saturating_sub(1)).unwrap_or(u32::MAX);
            index.entries.push(ReviewDiffEntry {
                offset: 0,
                len: 0,
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: index.path,
                is_path: true,
            });
            return Self;
        }
        if raw.starts_with("@@") {
            index.saw_hunk = true;
            if let Ok(range) = HunkRange::try_from(raw) {
                index.old_no = range.old_start;
                index.new_no = range.new_start;
            }
            index.entries.push(ReviewDiffEntry {
                offset: line_offset,
                len: u32::try_from(len).unwrap_or(u32::MAX),
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: index.path,
                is_path: false,
            });
            return Self;
        }
        if !index.saw_hunk {
            return Self;
        }
        let (kind, old, new) = match raw.as_bytes().first() {
            Some(b'+') => {
                let line = index.new_no;
                index.new_no = index.new_no.saturating_add(1);
                (DiffKind::Add, None, Some(line))
            }
            Some(b'-') => {
                let line = index.old_no;
                index.old_no = index.old_no.saturating_add(1);
                (DiffKind::Remove, Some(line), None)
            }
            _ => {
                let old = index.old_no;
                let new = index.new_no;
                index.old_no = index.old_no.saturating_add(1);
                index.new_no = index.new_no.saturating_add(1);
                (DiffKind::Context, Some(old), Some(new))
            }
        };
        let prefix = usize::from(matches!(raw.as_bytes().first(), Some(b'+' | b'-' | b' ')));
        index.entries.push(ReviewDiffEntry {
            offset: line_offset.saturating_add(prefix as u64),
            len: u32::try_from(len.saturating_sub(prefix)).unwrap_or(u32::MAX),
            kind,
            old_no: old,
            new_no: new,
            path: index.path,
            is_path: false,
        });
        Self
    }
}

pub(super) struct ContentDiffSource(pub(super) DiffSource);

impl TryFrom<(&Path, &Path, &str, &str, HashSet<u32>)> for ContentDiffSource {
    type Error = GitError;

    fn try_from(
        (root, file, content, baseline, staged): (&Path, &Path, &str, &str, HashSet<u32>),
    ) -> Result<Self, Self::Error> {
        let target = ResolvedRepoPath::from((root, file)).0;
        let mut spool = NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        let display = target.to_string_lossy();
        write!(
            spool,
            "{}",
            PatchSplit::from((display.as_ref(), baseline, content))
        )
        .map_err(|error| GitError(format!("failed to write diff spool: {error}")))?;
        spool
            .as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        let highlight = if content.len() as u64 <= GitCommand::MAX_DIFF_FILE_BYTES {
            Some(FileHighlight::from((content.to_string(), file)))
        } else {
            None
        };
        let document = ReviewDiffDocument::from((
            ReviewDiffDocument::try_from((spool, false))?,
            Vec::new(),
            staged,
            highlight,
        ));
        Ok(Self(DiffSource::Review(Arc::new(document))))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ContentDiff<'a>(pub(crate) &'a Path);

impl TryFrom<(ContentDiff<'_>, &Path, &str)> for DiffSource {
    type Error = GitError;

    fn try_from(
        (diff, file, content): (ContentDiff<'_>, &Path, &str),
    ) -> Result<Self, Self::Error> {
        let target = ResolvedRepoPath::from((diff.0, file)).0;
        let spec = IndexPathSpec::from(target.as_path()).0;
        let mut command = GitCommand::from(diff.0).0;
        command.arg("show").arg(spec);
        let output = CommandOutput::try_from(&mut command)?.0;
        let baseline = if output.status.success() {
            String::from_utf8_lossy(&output.stdout).into_owned()
        } else {
            String::new()
        };
        let staged = StagedDiffLines::from((diff.0, target.as_path())).0;
        Ok(ContentDiffSource::try_from((diff.0, file, content, baseline.as_str(), staged))?.0)
    }
}
