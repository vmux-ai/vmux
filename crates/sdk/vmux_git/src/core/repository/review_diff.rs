use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::core::highlight::{FileHighlight, Highlighter};
use crate::core::parse;
use crate::event::{DiffKind, DiffLine};

use super::{GitError, GitRepository};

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
            Self::SourceLines(lines) => {
                Ok(super::branch_highlight::GitRepositoryHighlight(repository)
                    .highlight_diff_window(lines, top_line, rows))
            }
            Self::Review(document) => {
                document.window(super::GitRepositoryOps(repository).path(), top_line, rows)
            }
        }
    }

    #[cfg(test)]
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
