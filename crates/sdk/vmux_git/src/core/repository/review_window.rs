use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use tempfile::NamedTempFile;

use crate::core::command::{GitCommand, SpooledDiff};
use crate::core::highlight::{FileHighlight, HighlightedFileLine, HighlightedLine};
use crate::core::parse::{HunkIndex, SourceSpans};
use crate::event::{DiffKind, DiffLine, FileStatus};

use super::branch_diff::BranchDiff;
use super::branch_highlight::BranchCheckout;
use super::diff_spool::{DiffSpoolFile, StagedDiffLines};
use super::review_diff::{
    DiffSource, HighlightedDiff, ReviewDiffDocument, SpoolHunkRanges, StagedDiffSource,
    UnavailableDiffLine,
};
use super::review_index::ContentDiff;
use super::{GitError, GitRepositoryCmd, Repository, RepositoryQuery};

pub(super) struct ReviewDiffWindow(pub(super) u32, pub(super) Vec<DiffLine>);

impl TryFrom<(&ReviewDiffDocument, &Path, u32, u32)> for ReviewDiffWindow {
    type Error = GitError;

    fn try_from(
        (document, repository, top_line, rows): (&ReviewDiffDocument, &Path, u32, u32),
    ) -> Result<Self, Self::Error> {
        let total = u32::try_from(document.entries.len()).unwrap_or(u32::MAX);
        let start = top_line.min(total) as usize;
        let end = top_line.saturating_add(rows).min(total) as usize;
        let mut file = document
            .file
            .reopen()
            .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
        let mut lines = Vec::with_capacity(end.saturating_sub(start));
        let mut buffer = Vec::new();
        let mut highlight = match &document.highlight {
            Some(highlight) => Some(
                highlight
                    .lock()
                    .map_err(|_| GitError("diff syntax highlighter unavailable".to_string()))?,
            ),
            None => None,
        };
        for entry in &document.entries[start..end] {
            let path = document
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
                && entry
                    .old_no
                    .is_some_and(|line| document.staged.contains(&line))
            {
                kind = DiffKind::Staged;
            }
            let hunk =
                HunkIndex::from((document.hunks.as_slice(), kind, entry.old_no, entry.new_no)).0;
            let highlighted = match (entry.new_no, highlight.as_mut()) {
                (Some(number), Some(highlight))
                    if matches!(kind, DiffKind::Add | DiffKind::Context | DiffKind::Staged) =>
                {
                    HighlightedFileLine::try_from((&mut **highlight, number))?.0
                }
                _ => None,
            };
            let spans = if kind == DiffKind::Hunk {
                SourceSpans::from(text.as_str()).0
            } else {
                highlighted.unwrap_or_else(|| {
                    HighlightedLine::from((repository.join(path).as_path(), text.as_str())).0
                })
            };
            lines.push(DiffLine {
                kind,
                old_no: entry.old_no,
                new_no: entry.new_no,
                hunk,
                spans,
            });
        }
        Ok(Self(total, lines))
    }
}

#[derive(Clone, Copy)]
pub struct RepositoryDiff<'a>(pub &'a Path);

impl TryFrom<(RepositoryDiff<'_>, &str, u32)> for crate::DiffLines {
    type Error = GitError;

    fn try_from(
        (diff, reference, context): (RepositoryDiff<'_>, &str, u32),
    ) -> Result<Self, Self::Error> {
        let stdout = BranchDiff(diff.0).text(reference, context, Path::new(""))?;
        Ok(Self(HighlightedDiff::from((diff.0, stdout.as_str())).0))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &Path)> for crate::DiffLines {
    type Error = GitError;

    fn try_from((diff, file): (RepositoryDiff<'_>, &Path)) -> Result<Self, Self::Error> {
        let source = ReviewWindow(diff.0).file_source(file)?;
        source
            .window(&Repository::at(diff.0), 0, u32::MAX)
            .map(|(_, lines)| Self(lines))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &Path, &str)> for crate::DiffLines {
    type Error = GitError;

    fn try_from(
        (diff, file, content): (RepositoryDiff<'_>, &Path, &str),
    ) -> Result<Self, Self::Error> {
        let source = ContentDiff(diff.0).source_with_content(file, content)?;
        source
            .window(&Repository::at(diff.0), 0, u32::MAX)
            .map(|(_, lines)| Self(lines))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &str)> for crate::DiffLines {
    type Error = GitError;

    fn try_from((diff, reference): (RepositoryDiff<'_>, &str)) -> Result<Self, Self::Error> {
        let source = ReviewWindow(diff.0).commit_source(reference)?;
        source
            .window(&Repository::at(diff.0), 0, u32::MAX)
            .map(|(_, lines)| Self(lines))
    }
}

#[cfg(test)]
impl RepositoryDiff<'_> {
    pub fn branch_lines(self, reference: &str) -> Result<Vec<DiffLine>, GitError> {
        crate::DiffLines::try_from((self, reference, 3)).map(|lines| lines.0)
    }

    pub fn file_lines(self, file: &Path) -> Result<Vec<DiffLine>, GitError> {
        crate::DiffLines::try_from((self, file)).map(|lines| lines.0)
    }

    pub fn file_lines_with_content(
        self,
        file: &Path,
        content: &str,
    ) -> Result<Vec<DiffLine>, GitError> {
        crate::DiffLines::try_from((self, file, content)).map(|lines| lines.0)
    }

    pub fn commit_lines(self, reference: &str) -> Result<Vec<DiffLine>, GitError> {
        crate::DiffLines::try_from((self, reference)).map(|lines| lines.0)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ReviewWindow<'a>(pub(crate) &'a Path);

impl ReviewWindow<'_> {
    pub(crate) fn file_source(self, file: &Path) -> Result<DiffSource, GitError> {
        let target = GitRepositoryCmd(self.0).relative_path(file);
        if let Some((_, repository, branch)) = BranchCheckout(self.0)
            .submodules()
            .into_iter()
            .find(|(path, _, _)| path == &target)
        {
            let mut spool = NamedTempFile::new()
                .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
            BranchDiff(&repository.0).spool_at(&branch, 100_000, &target, spool.as_file_mut())?;
            let document = ReviewDiffDocument::read(spool, true)?;
            if !document.entries.is_empty() {
                return Ok(DiffSource::Review(Arc::new(document)));
            }
        }
        let staged = StagedDiffLines::from((self.0, target.as_path())).0;
        let unstaged = DiffSpoolFile::try_from((self.0, target.as_path(), false, 100_000))?.0;
        let document = ReviewDiffDocument::read(unstaged, false)?;
        if document.entries.is_empty() {
            if RepositoryQuery(self.0).status(file)?.file_status == FileStatus::Untracked {
                let content = BranchCheckout(self.0).read_diff_file(&target)?;
                if let Some(line) = UnavailableDiffLine::from((&content, file)).0 {
                    return Ok(DiffSource::ReadyLines(Arc::new(vec![line])));
                }
                return ContentDiff(self.0)
                    .source_with_content(file, &content.text.unwrap_or_default());
            }
            return Ok(StagedDiffSource::try_from((self.0, file, target.as_path(), staged))?.0);
        }
        let ranges = SpoolHunkRanges::try_from(
            DiffSpoolFile::try_from((self.0, target.as_path(), false, 0))?.0,
        )?
        .0;
        let highlight = BranchCheckout(self.0)
            .read_diff_file(&target)
            .ok()
            .and_then(|file_content| file_content.text)
            .map(|content| FileHighlight::from((content, file)));
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::from((
            document, ranges, staged, highlight,
        )))))
    }

    pub(crate) fn commit_source(self, reference: &str) -> Result<DiffSource, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let mut command = GitCommand::command(self.0);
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
        let file = SpooledDiff::try_from(&command)?.0;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }

    #[cfg(feature = "ui")]
    pub(crate) fn stash_source(self, reference: &str) -> Result<DiffSource, GitError> {
        let reference = GitRepositoryCmd(self.0).revision(reference)?;
        let mut command = GitCommand::command(self.0);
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
        let file = SpooledDiff::try_from(&command)?.0;
        Ok(DiffSource::Review(Arc::new(ReviewDiffDocument::read(
            file, true,
        )?)))
    }
}
