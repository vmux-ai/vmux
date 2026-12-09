use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::core::highlight::{FileHighlight, Highlighter};
use crate::core::parse;
use crate::driver::GitCommand;
use crate::event::{DiffKind, DiffLine, FileStatus};

use super::review_diff::{DiffFileContent, DiffSource, ReviewDiffDocument};
use super::{GitError, GitRepositoryCmd, GitRepositoryOps};

impl ReviewDiffDocument {
    pub(super) fn window(
        &self,
        repository: &Path,
        top_line: u32,
        rows: u32,
    ) -> Result<(u32, Vec<DiffLine>), GitError> {
        let total = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let start = top_line.min(total) as usize;
        let end = top_line.saturating_add(rows).min(total) as usize;
        let mut file = self
            .file
            .reopen()
            .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
        let mut lines = Vec::with_capacity(end.saturating_sub(start));
        let mut buffer = Vec::new();
        let mut highlight = match &self.highlight {
            Some(highlight) => Some(
                highlight
                    .lock()
                    .map_err(|_| GitError("diff syntax highlighter unavailable".to_string()))?,
            ),
            None => None,
        };
        for entry in &self.entries[start..end] {
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(GitError("git command canceled".to_string()));
            }
            let path = self
                .paths
                .get(entry.path as usize)
                .cloned()
                .unwrap_or_default();
            let text = if entry.is_path {
                path.to_string_lossy().into_owned()
            } else {
                buffer.resize(entry.len as usize, 0);
                file.seek(SeekFrom::Start(entry.offset))
                    .map_err(|error| GitError(format!("failed to seek diff spool: {error}")))?;
                file.read_exact(&mut buffer)
                    .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
                String::from_utf8_lossy(&buffer).into_owned()
            };
            let mut kind = entry.kind;
            if kind == DiffKind::Context
                && entry.old_no.is_some_and(|line| self.staged.contains(&line))
            {
                kind = DiffKind::Staged;
            }
            let hunk = parse::HunkRange::index_for(&self.hunks, kind, entry.old_no, entry.new_no);
            let highlighted = match (entry.new_no, highlight.as_mut()) {
                (Some(number), Some(highlight))
                    if matches!(kind, DiffKind::Add | DiffKind::Context | DiffKind::Staged) =>
                {
                    highlight.line(number)?
                }
                _ => None,
            };
            let spans = if kind == DiffKind::Hunk {
                parse::DiffParser::source_spans(&text)
            } else if let Some(spans) = highlighted {
                spans
            } else {
                Highlighter::line(&text, &repository.join(path))
            };
            lines.push(DiffLine {
                kind,
                old_no: entry.old_no,
                new_no: entry.new_no,
                hunk,
                spans,
            });
        }
        Ok((total, lines))
    }
}

impl GitRepositoryOps<'_> {
    pub fn diff_lines(&self, file: &Path) -> Result<Vec<DiffLine>, GitError> {
        let source = self.diff_source(file)?;
        source.window(self.0, 0, u32::MAX).map(|(_, lines)| lines)
    }

    pub(crate) fn diff_source(&self, file: &Path) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(self.0).relative_path(file);
        if let Some((_, repository, branch)) = self
            .branch_submodules()
            .into_iter()
            .find(|(path, _, _)| path == &target)
        {
            let mut spool = tempfile::NamedTempFile::new()
                .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
            GitRepositoryOps(&repository).branch_diff_spool_at(
                &branch,
                100_000,
                &target,
                spool.as_file_mut(),
            )?;
            let document = ReviewDiffDocument::read(spool, true)?;
            if !document.is_empty() {
                return Ok(DiffSource::Review(Arc::new(document)));
            }
        }
        let staged = self.staged_lines(&target);
        let unstaged = self.diff_spool(&target, false, 100_000)?;
        let document = ReviewDiffDocument::read(unstaged, false)?;
        if document.is_empty() {
            if self.status(file)?.file_status == FileStatus::Untracked {
                let content = self.read_diff_file(&target)?;
                if let Some(line) = content.unavailable_line(file) {
                    return Ok(DiffSource::ready_lines(vec![line]));
                }
                return self.diff_source_with_content(file, &content.text().unwrap_or_default());
            }
            return super::diff_spool::GitRepositoryRanges(self.0)
                .staged_only_source(file, &target, staged);
        }
        let ranges = super::diff_spool::GitRepositoryRanges(self.0).diff_ranges(&target, false)?;
        let highlight = self
            .read_diff_file(&target)
            .ok()
            .and_then(DiffFileContent::text)
            .map(|content| FileHighlight::new(content, file));
        Ok(DiffSource::Review(Arc::new(
            document.file_state(ranges, staged, highlight),
        )))
    }

    pub fn commit_diff_lines(&self, reference: &str) -> Result<Vec<DiffLine>, GitError> {
        let source = self.commit_diff_source(reference)?;
        source.window(self.0, 0, u32::MAX).map(|(_, lines)| lines)
    }

    pub(crate) fn commit_diff_source(&self, reference: &str) -> Result<DiffSource, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let mut command = GitCommand::command(&self.0.0);
        command.args([
            "show",
            "--no-ext-diff",
            "--no-textconv",
            "--format=",
            "--find-renames",
            "--find-copies",
            "--submodule=diff",
            "--unified=3",
            reference,
            "--",
        ]);
        let file = GitCommand::spool(&mut command)?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }

    pub fn stash_diff_lines(&self, reference: &str) -> Result<Vec<DiffLine>, GitError> {
        let source = self.stash_diff_source(reference)?;
        source.window(self.0, 0, u32::MAX).map(|(_, lines)| lines)
    }

    pub(crate) fn stash_diff_source(&self, reference: &str) -> Result<DiffSource, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let mut command = GitCommand::command(&self.0.0);
        command.args([
            "stash",
            "show",
            "--no-ext-diff",
            "--no-textconv",
            "--patch",
            "--include-untracked",
            "--find-renames",
            "--find-copies",
            "--submodule=diff",
            "--unified=3",
            reference,
        ]);
        let file = GitCommand::spool(&mut command)?;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }
}
