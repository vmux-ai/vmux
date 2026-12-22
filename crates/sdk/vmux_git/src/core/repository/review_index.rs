use std::collections::HashSet;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use similar::{ChangeTag, TextDiff};

use crate::core::command::GitCommand;
use crate::core::highlight::FileHighlight;
use crate::core::parse;
use crate::event::DiffKind;

use super::diff_spool::DiffSpoolOps;
use super::review_diff::{DiffSource, ReviewDiffDocument, ReviewDiffEntry};
use super::{GitError, GitRepository, GitRepositoryCmd};

impl ReviewDiffDocument {
    pub(super) fn index_line(
        entries: &mut Vec<ReviewDiffEntry>,
        paths: &mut Vec<PathBuf>,
        raw: &str,
        line_offset: u64,
        len: usize,
        state: &mut (u32, u32, u32, bool),
    ) {
        let (old_no, new_no, path, saw_hunk) = state;
        if raw.starts_with("\\ No newline") {
            return;
        }
        if let Ok(parse::DiffHeaderPath(next_path)) = parse::DiffHeaderPath::try_from(raw) {
            *saw_hunk = false;
            *old_no = 0;
            *new_no = 0;
            paths.push(PathBuf::from(next_path));
            *path = u32::try_from(paths.len().saturating_sub(1)).unwrap_or(u32::MAX);
            entries.push(ReviewDiffEntry {
                offset: 0,
                len: 0,
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: *path,
                is_path: true,
            });
            return;
        }
        if raw.starts_with("@@") {
            *saw_hunk = true;
            if let Some((old, new)) = parse::DiffParser::hunk_start(raw) {
                *old_no = old;
                *new_no = new;
            }
            entries.push(ReviewDiffEntry {
                offset: line_offset,
                len: u32::try_from(len).unwrap_or(u32::MAX),
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                path: *path,
                is_path: false,
            });
            return;
        }
        if !*saw_hunk {
            return;
        }
        let (kind, old, new) = match raw.as_bytes().first() {
            Some(b'+') => {
                let line = *new_no;
                *new_no = new_no.saturating_add(1);
                (DiffKind::Add, None, Some(line))
            }
            Some(b'-') => {
                let line = *old_no;
                *old_no = old_no.saturating_add(1);
                (DiffKind::Remove, Some(line), None)
            }
            _ => {
                let old = *old_no;
                let new = *new_no;
                *old_no = old_no.saturating_add(1);
                *new_no = new_no.saturating_add(1);
                (DiffKind::Context, Some(old), Some(new))
            }
        };
        let prefix = usize::from(matches!(raw.as_bytes().first(), Some(b'+' | b'-' | b' ')));
        entries.push(ReviewDiffEntry {
            offset: line_offset.saturating_add(prefix as u64),
            len: u32::try_from(len.saturating_sub(prefix)).unwrap_or(u32::MAX),
            kind,
            old_no: old,
            new_no: new,
            path: *path,
            is_path: false,
        });
    }
}

pub(crate) trait ContentDiffOps {
    fn diff_source_with_content(&self, file: &Path, content: &str) -> Result<DiffSource, GitError>;

    fn content_diff_source(
        &self,
        file: &Path,
        content: &str,
        baseline: &str,
        staged: HashSet<u32>,
    ) -> Result<DiffSource, GitError>;
}

impl ContentDiffOps for GitRepository {
    fn diff_source_with_content(&self, file: &Path, content: &str) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(&self.0).relative_path(file);
        let baseline = GitRepositoryCmd(&self.0).index_text(&target)?;
        let staged = self.staged_lines(&target);
        self.content_diff_source(file, content, &baseline, staged)
    }

    fn content_diff_source(
        &self,
        file: &Path,
        content: &str,
        baseline: &str,
        staged: HashSet<u32>,
    ) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(&self.0).relative_path(file);
        let mut spool = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        let display = target.to_string_lossy();
        let left = parse::DiffHeaderPath::format_segment("a/", &display);
        let right = parse::DiffHeaderPath::format_segment("b/", &display);
        writeln!(spool, "diff --git {left} {right}")
            .and_then(|_| writeln!(spool, "--- {left}"))
            .and_then(|_| writeln!(spool, "+++ {right}"))
            .and_then(|_| writeln!(spool, "@@ -1 +1 @@"))
            .map_err(|error| GitError(format!("failed to write diff spool: {error}")))?;
        for (index, change) in TextDiff::from_lines(baseline, content)
            .iter_all_changes()
            .enumerate()
        {
            if index % 256 == 0 && vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(GitError("git command canceled".to_string()));
            }
            let prefix = match change.tag() {
                ChangeTag::Equal => ' ',
                ChangeTag::Delete => '-',
                ChangeTag::Insert => '+',
            };
            write!(spool, "{prefix}{}", change.value())
                .map_err(|error| GitError(format!("failed to write diff spool: {error}")))?;
            if !change.value().ends_with('\n') {
                writeln!(spool)
                    .map_err(|error| GitError(format!("failed to write diff spool: {error}")))?;
            }
        }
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
