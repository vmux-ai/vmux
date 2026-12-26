use std::collections::{HashMap, HashSet};

use vmux_api::git::{DiffLine, GitDiffRow, GitDiffViewport};

use super::layout_update::{DiffFingerprint, DiffFingerprints};
use super::section::DiffPresentation;
use super::section_body::DiffRowHeight;

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffLayout {
    pub(super) sections: Vec<DiffSection>,
}

impl
    From<(
        &[DiffLine],
        &[GitDiffRow],
        &[String],
        &DiffFingerprints,
        bool,
    )> for DiffLayout
{
    fn from(
        (lines, rows, expected_paths, fingerprints, hunk_controls): (
            &[DiffLine],
            &[GitDiffRow],
            &[String],
            &DiffFingerprints,
            bool,
        ),
    ) -> Self {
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
        let mut ordered = Vec::with_capacity(expected_paths.len() + loose.len() + loaded.len());
        ordered.extend(loose);
        for path in expected_paths {
            ordered.push(
                loaded
                    .remove(path)
                    .unwrap_or_else(|| DiffSection::placeholder(path.clone())),
            );
        }
        for path in loaded_order {
            if let Some(section) = loaded.remove(&path) {
                ordered.push(section);
            }
        }
        Self { sections: ordered }
    }
}

impl DiffLayout {
    pub(super) fn group(
        lines: &[DiffLine],
        rows: &[GitDiffRow],
        expected_paths: &[String],
        fingerprints: &DiffFingerprints,
        hunk_controls: bool,
    ) -> Self {
        Self::from((lines, rows, expected_paths, fingerprints, hunk_controls))
    }

    pub(super) fn rebuild_from(
        &mut self,
        lines: &[DiffLine],
        rows: &[GitDiffRow],
        expected_paths: &[String],
        fingerprints: &DiffFingerprints,
        rows_from: u32,
        hunk_controls: bool,
    ) -> usize {
        let mut affected = self
            .sections
            .iter()
            .enumerate()
            .filter(|(_, section)| !section.placeholder && section.source_end > rows_from)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if affected.is_empty()
            && let Some((index, _)) = self
                .sections
                .iter()
                .enumerate()
                .filter(|(_, section)| !section.placeholder && section.source_start <= rows_from)
                .max_by_key(|(_, section)| section.source_start)
        {
            affected.push(index);
        }
        let rebuild_source = affected
            .iter()
            .filter_map(|index| self.sections.get(*index))
            .map(|section| section.source_start)
            .min()
            .unwrap_or(rows_from);
        let expected = expected_paths.iter().cloned().collect::<HashSet<_>>();
        let mut changed_from = self.sections.len();
        affected.sort_unstable();
        for index in affected.into_iter().rev() {
            changed_from = changed_from.min(index);
            let kept = self.sections[index].file_path.take();
            match kept.filter(|path| expected.contains(path)) {
                Some(path) => self.sections[index] = DiffSection::placeholder(path),
                None => drop(self.sections.remove(index)),
            }
        }
        let first = rows.partition_point(|row| row.end() <= rebuild_source);
        let tail =
            Self::from((lines, &rows[first..], &[][..], fingerprints, hunk_controls)).sections;
        for section in tail {
            if let Some(path) = section.file_path.as_ref() {
                let index = self
                    .sections
                    .iter()
                    .position(|current| current.file_path.as_ref() == Some(path));
                match index {
                    Some(index) => {
                        changed_from = changed_from.min(index);
                        self.sections[index] = section;
                    }
                    None => {
                        changed_from = changed_from.min(self.sections.len());
                        self.sections.push(section);
                    }
                }
            } else if let Some(index) = self
                .sections
                .iter()
                .position(|current| current.file_path.is_none())
            {
                changed_from = changed_from.min(index);
                self.sections[index] = section;
            } else {
                changed_from = 0;
                self.sections.insert(0, section);
            }
        }
        changed_from
    }

    pub(super) fn file_paths(&self) -> impl Iterator<Item = &str> {
        self.sections
            .iter()
            .filter(|section| !section.placeholder)
            .filter_map(|section| section.file_path.as_deref())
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

    pub(super) fn collapsed(&self, identity: &str, collapsed: &HashSet<String>) -> bool {
        self.file_path
            .as_ref()
            .is_some_and(|path| collapsed.contains(&format!("{identity}\0{path}")))
    }
}
