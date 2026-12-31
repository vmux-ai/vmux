use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::NamedTempFile;

use crate::core::command::{GitCommand, SpooledDiff};
use crate::core::highlight::{FileHighlight, HighlightedFileLine, HighlightedLine};
use crate::core::parse::{HunkIndex, SourceSpans};
use crate::event::{DiffKind, DiffLine, FileStatus, GitFileStatus};

use super::branch_diff::BranchDiff;
use super::branch_highlight::BranchCheckout;
use super::branch_spool::BranchDiffText;
use super::diff_spool::{DiffSpoolFile, StagedDiffLines};
use super::review_diff::{
    DiffFileContent, DiffSource, ReviewDiffDocument, SpoolHunkRanges, StagedDiffSource,
    UnavailableDiffLine,
};
use super::review_index::ContentDiff;
use super::{CatalogPage, GitError, Repository, ResolvedRepoPath};

pub(crate) struct ReviewDiffWindow {
    #[cfg(any(feature = "ui", test))]
    pub(crate) total: u32,
    pub(crate) lines: Vec<DiffLine>,
}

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
        #[cfg(not(any(feature = "ui", test)))]
        let _ = total;
        Ok(Self {
            #[cfg(any(feature = "ui", test))]
            total,
            lines,
        })
    }
}

#[derive(Clone, Copy)]
pub struct RepositoryDiff<'a>(pub &'a Path);

impl TryFrom<(RepositoryDiff<'_>, &str, u32)> for crate::DiffLines {
    type Error = GitError;

    fn try_from(
        (diff, reference, context): (RepositoryDiff<'_>, &str, u32),
    ) -> Result<Self, Self::Error> {
        let stdout =
            BranchDiffText::try_from((BranchDiff(diff.0), reference, context, Path::new("")))?.0;
        Ok(Self::from((diff.0, stdout.as_str())))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &Path)> for crate::DiffLines {
    type Error = GitError;

    fn try_from((diff, file): (RepositoryDiff<'_>, &Path)) -> Result<Self, Self::Error> {
        let source = DiffSource::try_from((ReviewWindow(diff.0), file))?;
        ReviewDiffWindow::try_from((&source, &Repository(diff.0.to_path_buf()), 0, u32::MAX))
            .map(|window| Self(window.lines))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &Path, &str)> for crate::DiffLines {
    type Error = GitError;

    fn try_from(
        (diff, file, content): (RepositoryDiff<'_>, &Path, &str),
    ) -> Result<Self, Self::Error> {
        let source = DiffSource::try_from((ContentDiff(diff.0), file, content))?;
        ReviewDiffWindow::try_from((&source, &Repository(diff.0.to_path_buf()), 0, u32::MAX))
            .map(|window| Self(window.lines))
    }
}

impl TryFrom<(RepositoryDiff<'_>, &str)> for crate::DiffLines {
    type Error = GitError;

    fn try_from((diff, reference): (RepositoryDiff<'_>, &str)) -> Result<Self, Self::Error> {
        let source = DiffSource::try_from((ReviewWindow(diff.0), reference))?;
        ReviewDiffWindow::try_from((&source, &Repository(diff.0.to_path_buf()), 0, u32::MAX))
            .map(|window| Self(window.lines))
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

impl TryFrom<(ReviewWindow<'_>, &Path)> for DiffSource {
    type Error = GitError;

    fn try_from((window, file): (ReviewWindow<'_>, &Path)) -> Result<Self, Self::Error> {
        let target = ResolvedRepoPath::from((window.0, file)).0;
        if let Some((_, repository, branch)) =
            Vec::<(PathBuf, Repository, String)>::from(BranchCheckout(window.0))
                .into_iter()
                .find(|(path, _, _)| path == &target)
        {
            let mut spool = NamedTempFile::new()
                .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
            let _ = BranchDiff::try_from((
                repository.0.as_path(),
                branch.as_str(),
                100_000,
                target.as_path(),
                spool.as_file_mut(),
            ))?;
            let document = ReviewDiffDocument::try_from((spool, true))?;
            if !document.entries.is_empty() {
                return Ok(Self::Review(Arc::new(document)));
            }
        }
        let staged = StagedDiffLines::from((window.0, target.as_path())).0;
        let unstaged = DiffSpoolFile::try_from((window.0, target.as_path(), false, 100_000))?.0;
        let document = ReviewDiffDocument::try_from((unstaged, false))?;
        if document.entries.is_empty() {
            let file_status = CatalogPage::<GitFileStatus>::try_from((
                window.0,
                [file.to_path_buf()].as_slice(),
            ))?
            .entries
            .pop()
            .ok_or_else(|| GitError("missing git status result".into()))?
            .file_status;
            if file_status == FileStatus::Untracked {
                let content =
                    DiffFileContent::try_from((BranchCheckout(window.0), target.as_path()))?;
                if let Some(line) = UnavailableDiffLine::from((&content, file)).0 {
                    return Ok(Self::ReadyLines(Arc::new(vec![line])));
                }
                return Self::try_from((
                    ContentDiff(window.0),
                    file,
                    content.text.as_deref().unwrap_or_default(),
                ));
            }
            return Ok(StagedDiffSource::try_from((window.0, file, target.as_path(), staged))?.0);
        }
        let ranges = SpoolHunkRanges::try_from(
            DiffSpoolFile::try_from((window.0, target.as_path(), false, 0))?.0,
        )?
        .0;
        let highlight = DiffFileContent::try_from((BranchCheckout(window.0), target.as_path()))
            .ok()
            .and_then(|file_content| file_content.text)
            .map(|content| FileHighlight::from((content, file)));
        Ok(Self::Review(Arc::new(ReviewDiffDocument::from((
            document, ranges, staged, highlight,
        )))))
    }
}

impl TryFrom<(ReviewWindow<'_>, &str)> for DiffSource {
    type Error = GitError;

    fn try_from((window, reference): (ReviewWindow<'_>, &str)) -> Result<Self, Self::Error> {
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        let mut command = GitCommand::from(window.0).0;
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
        Ok(Self::Review(Arc::new(ReviewDiffDocument::try_from((
            file, true,
        ))?)))
    }
}

#[cfg(feature = "ui")]
impl TryFrom<(ReviewWindow<'_>, &str, bool)> for DiffSource {
    type Error = GitError;

    fn try_from(
        (window, reference, is_stash): (ReviewWindow<'_>, &str, bool),
    ) -> Result<Self, Self::Error> {
        if !is_stash {
            return Self::try_from((window, reference));
        }
        if reference.is_empty()
            || reference.starts_with('-')
            || reference
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(GitError("invalid Git revision".to_string()));
        }
        let mut command = GitCommand::from(window.0).0;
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
        Ok(Self::Review(Arc::new(ReviewDiffDocument::try_from((
            file, true,
        ))?)))
    }
}
