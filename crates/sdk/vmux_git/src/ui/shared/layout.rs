use std::collections::{HashMap, HashSet};

use crate::event::{DiffLine, GitDiffRow, GitDiffViewport};

use super::layout_update::{DiffFingerprint, DiffFingerprints};
use super::section::DiffPresentation;
use super::section_body::{DiffRenderWindow, DiffRowHeight};

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffLayout {
    pub(super) sections: Vec<DiffSection>,
}

impl DiffLayout {
    pub(super) fn group(
        lines: &[DiffLine],
        rows: &[GitDiffRow],
        expected_paths: &[String],
        fingerprints: &DiffFingerprints,
        hunk_controls: bool,
    ) -> Self {
        let sections = Self::group_rows(lines, rows, fingerprints, hunk_controls);
        Self::ordered(sections, expected_paths)
    }

    pub(super) fn group_rows(
        lines: &[DiffLine],
        rows: &[GitDiffRow],
        fingerprints: &DiffFingerprints,
        hunk_controls: bool,
    ) -> Vec<DiffSection> {
        let mut sections: Vec<DiffSection> = Vec::new();
        for row in rows {
            let file_path = match row {
                GitDiffRow::Line(index) => lines
                    .get(*index as usize)
                    .and_then(DiffLine::file_path)
                    .map(str::to_string),
                GitDiffRow::Gap { .. } => None,
            };
            if let Some(file_path) = file_path {
                let fingerprint = fingerprints.get(&file_path);
                let mut section = DiffSection::new(Some(file_path), fingerprint);
                section.source_start = row.start();
                section.source_end = row.end();
                sections.push(section);
                continue;
            }
            if sections.is_empty() {
                let mut section = DiffSection::new(None, None);
                section.source_start = row.start();
                sections.push(section);
            }
            if let Some(section) = sections.last_mut() {
                let hunk_control = match row {
                    GitDiffRow::Line(index) => {
                        hunk_controls
                            && DiffPresentation::hunk_end(lines, *index as usize).is_some()
                    }
                    GitDiffRow::Gap { .. } => false,
                };
                section.push(*row, hunk_control);
            }
        }
        sections
    }

    fn ordered(sections: Vec<DiffSection>, expected_paths: &[String]) -> Self {
        if expected_paths.is_empty() {
            return Self { sections };
        }
        let mut loaded = HashMap::new();
        let mut loaded_order = Vec::new();
        let mut loose = Vec::new();
        for section in sections {
            match section.file_path.as_ref() {
                Some(path) => {
                    loaded_order.push(path.clone());
                    loaded.insert(path.clone(), section);
                }
                None => loose.push(section),
            }
        }
        let mut sections = Vec::with_capacity(expected_paths.len() + loose.len() + loaded.len());
        sections.extend(loose);
        for path in expected_paths {
            sections.push(
                loaded
                    .remove(path)
                    .unwrap_or_else(|| DiffSection::placeholder(path.clone())),
            );
        }
        for path in loaded_order {
            if let Some(section) = loaded.remove(&path) {
                sections.push(section);
            }
        }
        Self { sections }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct DiffLayoutRevision {
    pub(super) version: u64,
    pub(super) changed_from: usize,
}

#[derive(Default)]
pub(super) struct DiffLayoutCache {
    pub(super) has_viewport: bool,
    pub(super) generation: u64,
    revision: u64,
    first_line: u32,
    expected_paths: Vec<String>,
    hunk_controls: bool,
    pub(super) layout: DiffLayout,
    pub(super) version: u64,
    pub(super) changed_from: usize,
}

impl DiffLayoutCache {
    pub(super) fn update(
        &mut self,
        viewport: Option<&GitDiffViewport>,
        rows: &[GitDiffRow],
        expected_paths: &[String],
        fingerprints: &DiffFingerprints,
        rows_from: Option<u32>,
        hunk_controls: bool,
    ) -> DiffLayoutRevision {
        let Some(viewport) = viewport else {
            if !self.has_viewport
                && self.expected_paths == expected_paths
                && self.hunk_controls == hunk_controls
            {
                return self.revision();
            }
            let pending = DiffLayout::group(&[], &[], expected_paths, fingerprints, hunk_controls);
            if self.layout.sections != pending.sections {
                self.layout = pending;
                self.changed_from = 0;
                self.version = self.version.wrapping_add(1).max(1);
            }
            self.hunk_controls = hunk_controls;
            self.generation = 0;
            self.has_viewport = false;
            self.revision = 0;
            self.first_line = 0;
            self.expected_paths.clear();
            self.expected_paths.extend_from_slice(expected_paths);
            return self.revision();
        };
        if self.has_viewport
            && self.generation == viewport.generation
            && self.revision == viewport.revision
            && self.first_line == viewport.first_line
            && self.expected_paths == expected_paths
            && self.hunk_controls == hunk_controls
            && rows_from.is_some()
        {
            return self.revision();
        }
        let append_rows_from = rows_from.filter(|_| {
            self.has_viewport
                && self.generation == viewport.generation
                && self.first_line == viewport.first_line
                && viewport.revision > self.revision
                && self.expected_paths == expected_paths
                && self.hunk_controls == hunk_controls
        });
        self.changed_from = if let Some(rows_from) = append_rows_from {
            self.layout.rebuild_from(
                &viewport.lines,
                rows,
                expected_paths,
                fingerprints,
                rows_from,
                hunk_controls,
            )
        } else {
            self.layout = DiffLayout::group(
                &viewport.lines,
                rows,
                expected_paths,
                fingerprints,
                hunk_controls,
            );
            0
        };
        self.hunk_controls = hunk_controls;
        self.generation = viewport.generation;
        self.has_viewport = true;
        self.revision = viewport.revision;
        self.first_line = viewport.first_line;
        self.expected_paths.clear();
        self.expected_paths.extend_from_slice(expected_paths);
        self.version = self.version.wrapping_add(1).max(1);
        self.revision()
    }

    fn revision(&self) -> DiffLayoutRevision {
        DiffLayoutRevision {
            version: self.version,
            changed_from: self.changed_from,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct DiffSection {
    pub(super) file_path: Option<String>,
    pub(super) fingerprint: Option<DiffFingerprint>,
    pub(super) placeholder: bool,
    pub(super) rows: Vec<GitDiffRow>,
    pub(super) row_offsets: Vec<f64>,
    pub(super) source_start: u32,
    pub(super) source_end: u32,
}

impl DiffSection {
    pub(super) fn new(file_path: Option<String>, fingerprint: Option<DiffFingerprint>) -> Self {
        Self {
            file_path,
            fingerprint,
            placeholder: false,
            rows: Vec::new(),
            row_offsets: vec![0.0],
            source_start: 0,
            source_end: 0,
        }
    }

    pub(super) fn placeholder(file_path: String) -> Self {
        Self {
            file_path: Some(file_path),
            fingerprint: None,
            placeholder: true,
            rows: Vec::new(),
            row_offsets: vec![0.0],
            source_start: 0,
            source_end: 0,
        }
    }

    pub(super) fn push(&mut self, row: GitDiffRow, hunk_control: bool) {
        let base = self.row_offsets.last().copied().unwrap_or_default();
        self.rows.push(row);
        self.row_offsets
            .push(base + DiffRowHeight(row).px(hunk_control));
        self.source_end = self.source_end.max(row.end());
    }

    pub(super) fn margin(&self, index: usize) -> f64 {
        if self.file_path.is_some() && index > 0 {
            DiffRenderWindow::SECTION_GAP
        } else {
            0.0
        }
    }

    pub(super) fn collapsed(&self, identity: &str, collapsed: &HashSet<String>) -> bool {
        self.file_path
            .as_ref()
            .is_some_and(|path| collapsed.contains(&format!("{identity}\0{path}")))
    }

    pub(super) fn height(&self, index: usize, identity: &str, collapsed: &HashSet<String>) -> f64 {
        if self.placeholder {
            return self.margin(index) + DiffRenderWindow::PLACEHOLDER_HEIGHT;
        }
        let header = self
            .file_path
            .as_ref()
            .map_or(0.0, |_| DiffRenderWindow::FILE_HEADER_HEIGHT);
        let rows = if self.collapsed(identity, collapsed) {
            0.0
        } else {
            self.row_offsets.last().copied().unwrap_or_default()
        };
        self.margin(index) + header + rows
    }
}
