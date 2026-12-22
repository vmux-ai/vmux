use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::core::highlight::{FileHighlight, Highlighter};
use crate::core::parse;
use crate::event::{DiffKind, DiffLine};

use super::branch_highlight::BranchHighlightOps;
use super::diff_spool::DiffSpoolOps;
use super::review_index::ContentDiffOps;
use super::{GitError, GitRepository, RepositoryExt};

pub(super) struct DiffFileContent {
    pub(super) text: Option<String>,
    pub(super) too_large_bytes: u64,
}

impl DiffFileContent {
    pub(super) fn from_text(content: String) -> Self {
        Self {
            text: Some(content),
            too_large_bytes: 0,
        }
    }

    pub(super) fn too_large(bytes: u64) -> Self {
        Self {
            text: None,
            too_large_bytes: bytes,
        }
    }

    pub(super) fn text(self) -> Option<String> {
        self.text
    }

    pub(super) fn unavailable_line(&self, file: &Path) -> Option<DiffLine> {
        if self.text.is_some() {
            return None;
        }
        let megabytes = self.too_large_bytes as f64 / (1024.0 * 1024.0);
        let text = format!("Preview unavailable for this {megabytes:.1} MB file");
        Some(DiffLine {
            kind: DiffKind::Context,
            old_no: None,
            new_no: None,
            hunk: None,
            spans: Highlighter::line(&text, file),
        })
    }

    pub(super) fn read_hunk_ranges(
        file: tempfile::NamedTempFile,
    ) -> Result<Vec<parse::HunkRange>, GitError> {
        let opened = file
            .reopen()
            .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
        let (mut reader, mut ranges, mut buf, mut index) =
            (BufReader::new(opened), Vec::new(), Vec::new(), 0usize);
        loop {
            if index.is_multiple_of(256) && vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(GitError("git command canceled".to_string()));
            }
            buf.clear();
            let read = reader
                .read_until(b'\n', &mut buf)
                .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?;
            if read == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Some(range) = parse::HunkRange::parse(line.trim_end_matches(['\r', '\n'])) {
                ranges.push(range);
            }
            index += 1;
        }
        Ok(ranges)
    }
}

#[derive(Clone)]
pub(crate) enum DiffSource {
    ReadyLines(Arc<Vec<DiffLine>>),
    #[cfg(test)]
    SourceLines(Arc<Vec<DiffLine>>),
    Review(Arc<ReviewDiffDocument>),
}

impl DiffSource {
    pub(crate) fn ready_lines(lines: Vec<DiffLine>) -> Self {
        Self::ReadyLines(Arc::new(lines))
    }

    #[cfg(test)]
    pub(crate) fn shared_source_lines(lines: Arc<Vec<DiffLine>>) -> Self {
        Self::SourceLines(lines)
    }

    pub(crate) fn window(
        &self,
        repository: &GitRepository,
        top_line: u32,
        rows: u32,
    ) -> Result<(u32, Vec<DiffLine>), GitError> {
        match self {
            Self::ReadyLines(lines) => Ok(parse::DiffParser::window(lines, top_line, rows)),
            #[cfg(test)]
            Self::SourceLines(lines) => Ok(Self::highlight_diff_window(
                repository.path(),
                lines,
                top_line,
                rows,
            )),
            Self::Review(document) => document.window(repository.path(), top_line, rows),
        }
    }

    pub(super) fn highlight_diff(root: &Path, stdout: &str) -> Vec<DiffLine> {
        let mut lines = parse::DiffParser::parse_review(stdout);
        let mut path = PathBuf::new();
        Self::highlight_diff_slice(root, &mut lines, &mut path);
        lines
    }

    fn highlight_diff_slice(root: &Path, lines: &mut [DiffLine], path: &mut PathBuf) {
        for (index, line) in lines.iter_mut().enumerate() {
            if index % 256 == 0 && vmux_job::blocking::BlockingCancellation::canceled() {
                break;
            }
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
            line.spans = Highlighter::line(&text, path);
        }
    }

    pub(super) fn staged_only(
        repository: &GitRepository,
        file: &Path,
        target: &Path,
        staged: HashSet<u32>,
    ) -> Result<Self, GitError> {
        let staged_diff = repository.diff_spool(target, true, 100_000)?;
        let document = ReviewDiffDocument::read(staged_diff, true)?;
        if document.is_empty() {
            return Ok(Self::Review(Arc::new(document)));
        }
        let Some(content) = repository
            .read_diff_file(target)
            .ok()
            .and_then(DiffFileContent::text)
        else {
            return Ok(Self::Review(Arc::new(document)));
        };
        repository.content_diff_source(file, &content, &content, staged)
    }
}

#[cfg(test)]
impl DiffSource {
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
        Self::highlight_diff_slice(root, &mut lines, &mut path);
        (total, lines)
    }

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
            Self::ReadyLines(_) | Self::SourceLines(_) => 0,
        }
    }
}

pub(crate) struct ReviewDiffDocument {
    pub(super) file: Arc<tempfile::NamedTempFile>,
    pub(super) entries: Vec<ReviewDiffEntry>,
    pub(super) paths: Vec<PathBuf>,
    pub(super) hunks: Vec<parse::HunkRange>,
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

impl ReviewDiffDocument {
    pub(super) fn read(
        file: tempfile::NamedTempFile,
        include_single_file: bool,
    ) -> Result<Self, GitError> {
        let mut reader = BufReader::new(
            file.reopen()
                .map_err(|error| GitError(format!("failed to read diff spool: {error}")))?,
        );
        let mut entries = Vec::new();
        let mut paths = Vec::new();
        let mut buffer = Vec::new();
        let mut offset = 0u64;
        let mut state = (0u32, 0u32, 0u32, false);
        loop {
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(GitError("git command canceled".to_string()));
            }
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
            Self::index_line(&mut entries, &mut paths, &raw, line_offset, len, &mut state);
        }
        if !include_single_file && paths.len() <= 1 {
            entries.retain(|entry| !entry.is_path);
        }
        Ok(Self {
            file: Arc::new(file),
            entries,
            paths,
            hunks: Vec::new(),
            staged: HashSet::new(),
            highlight: None,
        })
    }

    pub(super) fn file_state(
        mut self,
        hunks: Vec<parse::HunkRange>,
        staged: HashSet<u32>,
        highlight: Option<FileHighlight>,
    ) -> Self {
        self.entries.retain(|entry| entry.kind != DiffKind::Hunk);
        self.hunks = hunks;
        self.staged = staged;
        self.highlight = highlight.map(Mutex::new);
        self
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
