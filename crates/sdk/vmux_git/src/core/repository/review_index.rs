use std::collections::HashSet;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vmux_diff::{GitDiffPath, HunkRange, PatchSplit};

use crate::core::command::GitCommand;
use crate::core::highlight::FileHighlight;
use crate::event::DiffKind;

use super::diff_spool::DiffSpool;
use super::review_diff::{DiffSource, ReviewDiffDocument, ReviewDiffEntry};
use super::{GitError, GitRepositoryCmd};

#[derive(Default)]
pub(super) struct ReviewDiffIndex {
    pub(super) entries: Vec<ReviewDiffEntry>,
    pub(super) paths: Vec<PathBuf>,
    old_no: u32,
    new_no: u32,
    path: u32,
    saw_hunk: bool,
}

impl ReviewDiffIndex {
    pub(super) fn push_line(&mut self, raw: &str, line_offset: u64, len: usize) {
        if raw.starts_with("\\ No newline") {
            return;
        }
        if let Ok(GitDiffPath(next_path)) = GitDiffPath::try_from(raw) {
            self.saw_hunk = false;
            self.old_no = 0;
            self.new_no = 0;
            self.paths.push(PathBuf::from(next_path));
            self.path = u32::try_from(self.paths.len().saturating_sub(1)).unwrap_or(u32::MAX);
            self.entries.push(ReviewDiffEntry {
                offset: 0,
                len: 0,
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: self.path,
                is_path: true,
            });
            return;
        }
        if raw.starts_with("@@") {
            self.saw_hunk = true;
            if let Some(range) = HunkRange::parse(raw) {
                self.old_no = range.old_start;
                self.new_no = range.new_start;
            }
            self.entries.push(ReviewDiffEntry {
                offset: line_offset,
                len: u32::try_from(len).unwrap_or(u32::MAX),
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: self.path,
                is_path: false,
            });
            return;
        }
        if !self.saw_hunk {
            return;
        }
        let (kind, old, new) = match raw.as_bytes().first() {
            Some(b'+') => {
                let line = self.new_no;
                self.new_no = self.new_no.saturating_add(1);
                (DiffKind::Add, None, Some(line))
            }
            Some(b'-') => {
                let line = self.old_no;
                self.old_no = self.old_no.saturating_add(1);
                (DiffKind::Remove, Some(line), None)
            }
            _ => {
                let old = self.old_no;
                let new = self.new_no;
                self.old_no = self.old_no.saturating_add(1);
                self.new_no = self.new_no.saturating_add(1);
                (DiffKind::Context, Some(old), Some(new))
            }
        };
        let prefix = usize::from(matches!(raw.as_bytes().first(), Some(b'+' | b'-' | b' ')));
        self.entries.push(ReviewDiffEntry {
            offset: line_offset.saturating_add(prefix as u64),
            len: u32::try_from(len.saturating_sub(prefix)).unwrap_or(u32::MAX),
            kind,
            old_no: old,
            new_no: new,
            path: self.path,
            is_path: false,
        });
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ContentDiff<'a>(pub(crate) &'a Path);

impl ContentDiff<'_> {
    pub(crate) fn source_with_content(
        self,
        file: &Path,
        content: &str,
    ) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(self.0).relative_path(file);
        let baseline = GitRepositoryCmd(self.0).index_text(&target)?;
        let staged = DiffSpool(self.0).staged_lines(&target);
        self.source(file, content, &baseline, staged)
    }

    pub(super) fn source(
        self,
        file: &Path,
        content: &str,
        baseline: &str,
        staged: HashSet<u32>,
    ) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(self.0).relative_path(file);
        let mut spool = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        let display = target.to_string_lossy();
        PatchSplit::write_git_full(&mut spool, &display, baseline, content)
            .map_err(|error| GitError(format!("failed to write diff spool: {error}")))?;
        spool
            .as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        let highlight = if content.len() as u64 <= GitCommand::MAX_DIFF_FILE_BYTES {
            Some(FileHighlight::new(content.to_string(), file))
        } else {
            None
        };
        let document =
            ReviewDiffDocument::read(spool, false)?.file_state(Vec::new(), staged, highlight);
        Ok(DiffSource::Review(Arc::new(document)))
    }
}
