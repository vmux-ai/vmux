use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tempfile::NamedTempFile;

use crate::core::highlight::{FileHighlight, HighlightedLine};
use crate::core::parse::{DiffWindowSlice, HunkRange};
use crate::event::{DiffKind, DiffLine};

use super::branch_highlight::BranchCheckout;
use super::diff_spool::DiffSpoolFile;
use super::review_index::{ContentDiffSource, IndexedDiffLine, ReviewDiffIndex};
use super::review_window::ReviewDiffWindow;
use super::{GitError, Repository};

pub(super) struct DiffFileContent {
    pub(super) text: Option<String>,
    pub(super) too_large_bytes: u64,
}

impl From<String> for DiffFileContent {
    fn from(content: String) -> Self {
        Self {
            text: Some(content),
            too_large_bytes: 0,
        }
    }
}

impl From<u64> for DiffFileContent {
    fn from(bytes: u64) -> Self {
        Self {
            text: None,
            too_large_bytes: bytes,
        }
    }
}

pub(super) struct UnavailableDiffLine(pub(super) Option<DiffLine>);

impl From<(&DiffFileContent, &Path)> for UnavailableDiffLine {
    fn from((content, file): (&DiffFileContent, &Path)) -> Self {
        if content.text.is_some() {
            return Self(None);
        }
        let megabytes = content.too_large_bytes as f64 / (1024.0 * 1024.0);
        let text = format!("Preview unavailable for this {megabytes:.1} MB file");
        Self(Some(DiffLine {
            kind: DiffKind::Context,
            old_no: None,
            new_no: None,
            hunk: None,
            spans: HighlightedLine::from((file, text.as_str())).0,
        }))
    }
}

pub(super) struct SpoolHunkRanges(pub(super) Vec<HunkRange>);

impl TryFrom<NamedTempFile> for SpoolHunkRanges {
    type Error = GitError;

    fn try_from(file: NamedTempFile) -> Result<Self, Self::Error> {
        let opened = file
            .reopen()
            .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
        let (mut reader, mut ranges, mut buf) = (BufReader::new(opened), Vec::new(), Vec::new());
        loop {
            buf.clear();
            let read = reader
                .read_until(b'\n', &mut buf)
                .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
            if read == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Ok(range) = HunkRange::try_from(line.trim_end_matches(['\r', '\n'])) {
                ranges.push(range);
            }
        }
        Ok(Self(ranges))
    }
}

struct HighlightedDiffSlice;

impl From<(&Path, &mut [DiffLine], &mut PathBuf)> for HighlightedDiffSlice {
    fn from((root, lines, path): (&Path, &mut [DiffLine], &mut PathBuf)) -> Self {
        for line in lines.iter_mut() {
            let text = line
                .spans
                .first()
                .map(|span| span.text.clone())
                .unwrap_or_default();
            if matches!(line.kind, DiffKind::Hunk) {
                if !text.starts_with("@@") && !text.is_empty() {
                    *path = root.join(&text);
                }
                continue;
            }
            line.spans = HighlightedLine::from((path.as_path(), text.as_str())).0;
        }
        Self
    }
}

impl From<(&Path, &str)> for crate::DiffLines {
    fn from((root, stdout): (&Path, &str)) -> Self {
        let mut lines = Self::from((stdout, true)).0;
        let mut path = PathBuf::new();
        let _ = HighlightedDiffSlice::from((root, lines.as_mut_slice(), &mut path));
        Self(lines)
    }
}

pub(super) struct StagedDiffSource(pub(super) DiffSource);

impl TryFrom<(&Path, &Path, &Path, HashSet<u32>)> for StagedDiffSource {
    type Error = GitError;

    fn try_from(
        (repository, file, target, staged): (&Path, &Path, &Path, HashSet<u32>),
    ) -> Result<Self, Self::Error> {
        let staged_diff = DiffSpoolFile::try_from((repository, target, true, 100_000))?.0;
        let document = ReviewDiffDocument::try_from((staged_diff, true))?;
        if document.entries.is_empty() {
            return Ok(Self(DiffSource::Review(Arc::new(document))));
        }
        let Some(content) = DiffFileContent::try_from((BranchCheckout(repository), target))
            .ok()
            .and_then(|file_content| file_content.text)
        else {
            return Ok(Self(DiffSource::Review(Arc::new(document))));
        };
        Ok(Self(
            ContentDiffSource::try_from((
                repository,
                file,
                content.as_str(),
                content.as_str(),
                staged,
            ))?
            .0,
        ))
    }
}

#[derive(Clone)]
pub(crate) enum DiffSource {
    ReadyLines(Arc<Vec<DiffLine>>),
    #[cfg(all(feature = "ui", test))]
    SourceLines(Arc<Vec<DiffLine>>),
    Review(Arc<ReviewDiffDocument>),
}

impl TryFrom<(&DiffSource, &Repository, u32, u32)> for ReviewDiffWindow {
    type Error = GitError;

    fn try_from(
        (source, repository, top_line, rows): (&DiffSource, &Repository, u32, u32),
    ) -> Result<Self, Self::Error> {
        match source {
            DiffSource::ReadyLines(lines) => {
                let DiffWindowSlice(total, slice) =
                    DiffWindowSlice::from((lines.as_slice(), top_line, rows));
                #[cfg(not(any(feature = "ui", test)))]
                let _ = total;
                Ok(Self {
                    #[cfg(any(feature = "ui", test))]
                    total,
                    lines: slice,
                })
            }
            #[cfg(all(feature = "ui", test))]
            DiffSource::SourceLines(lines) => {
                let (total, slice) =
                    DiffSource::highlight_diff_window(&repository.0, lines, top_line, rows);
                Ok(Self {
                    total,
                    lines: slice,
                })
            }
            DiffSource::Review(document) => {
                Self::try_from((document.as_ref(), repository.0.as_path(), top_line, rows))
            }
        }
    }
}

#[cfg(test)]
impl DiffSource {
    #[cfg(feature = "ui")]
    pub(crate) fn shared_source_lines(lines: Arc<Vec<DiffLine>>) -> Self {
        Self::SourceLines(lines)
    }

    #[cfg(feature = "ui")]
    fn highlight_diff_window(
        root: &Path,
        source: &[DiffLine],
        top_line: u32,
        rows: u32,
    ) -> (u32, Vec<DiffLine>) {
        let total = u32::try_from(source.len()).unwrap_or(u32::MAX);
        let start = top_line.min(total) as usize;
        let end = top_line.saturating_add(rows).min(total) as usize;
        let mut path = source[..start]
            .iter()
            .rev()
            .find_map(Self::diff_line_path)
            .map(|path| root.join(path))
            .unwrap_or_default();
        let mut lines = source[start..end].to_vec();
        let _ = HighlightedDiffSlice::from((root, lines.as_mut_slice(), &mut path));
        (total, lines)
    }

    #[cfg(feature = "ui")]
    fn diff_line_path(line: &DiffLine) -> Option<&str> {
        if !matches!(line.kind, DiffKind::Hunk) {
            return None;
        }
        let text = line.spans.first()?.text.as_str();
        (!text.starts_with("@@") && !text.is_empty()).then_some(text)
    }

    pub(super) fn take_highlighted_lines(&self) -> usize {
        match self {
            Self::Review(document) => document
                .highlight
                .as_ref()
                .map(|highlight| highlight.lock().unwrap().take_highlighted_lines())
                .unwrap_or(0),
            Self::ReadyLines(_) => 0,
            #[cfg(all(feature = "ui", test))]
            Self::SourceLines(_) => 0,
        }
    }
}

pub(crate) struct ReviewDiffDocument {
    pub(super) file: Arc<NamedTempFile>,
    pub(super) entries: Vec<ReviewDiffEntry>,
    pub(super) paths: Vec<PathBuf>,
    pub(super) hunks: Vec<HunkRange>,
    pub(super) staged: HashSet<u32>,
    pub(super) highlight: Option<Mutex<FileHighlight>>,
}

pub(super) struct ReviewDiffEntry {
    pub(super) offset: u64,
    pub(super) len: u32,
    pub(super) kind: DiffKind,
    pub(super) old_no: Option<u32>,
    pub(super) new_no: Option<u32>,
    pub(super) path: u32,
    pub(super) is_path: bool,
}

impl
    From<(
        ReviewDiffDocument,
        Vec<HunkRange>,
        HashSet<u32>,
        Option<FileHighlight>,
    )> for ReviewDiffDocument
{
    fn from(
        (mut document, hunks, staged, highlight): (
            ReviewDiffDocument,
            Vec<HunkRange>,
            HashSet<u32>,
            Option<FileHighlight>,
        ),
    ) -> Self {
        document
            .entries
            .retain(|entry| entry.kind != DiffKind::Hunk);
        document.hunks = hunks;
        document.staged = staged;
        document.highlight = highlight.map(Mutex::new);
        document
    }
}

impl TryFrom<(NamedTempFile, bool)> for ReviewDiffDocument {
    type Error = GitError;

    fn try_from((file, include_single_file): (NamedTempFile, bool)) -> Result<Self, Self::Error> {
        let mut reader = BufReader::new(
            file.reopen()
                .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?,
        );
        let mut index = ReviewDiffIndex::default();
        let mut buffer = Vec::new();
        let mut offset = 0u64;
        loop {
            buffer.clear();
            let read = reader
                .read_until(b'\n', &mut buffer)
                .map_err(|error| GitError(format!("failed to index diff spool: {error}")))?;
            if read == 0 {
                break;
            }
            let line_offset = offset;
            offset = offset.saturating_add(read as u64);
            let mut len = buffer.len();
            if buffer.get(len.saturating_sub(1)) == Some(&b'\n') {
                len -= 1;
            }
            if buffer.get(len.saturating_sub(1)) == Some(&b'\r') {
                len -= 1;
            }
            let raw = String::from_utf8_lossy(&buffer[..len]);
            let _ = IndexedDiffLine::from((&mut index, raw.as_ref(), line_offset, len));
        }
        if !include_single_file && index.paths.len() <= 1 {
            index.entries.retain(|entry| !entry.is_path);
        }
        Ok(Self {
            file: Arc::new(file),
            entries: index.entries,
            paths: index.paths,
            hunks: Vec::new(),
            staged: HashSet::new(),
            highlight: None,
        })
    }
}
