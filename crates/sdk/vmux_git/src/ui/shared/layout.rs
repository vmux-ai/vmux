use std::collections::HashMap;
use std::ops::Range;

use crate::event::{DiffLine, GitDiffRow, GitDiffViewport};

use super::layout_update::{DiffFingerprint, DiffFingerprints};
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
        let mut grouped: Vec<DiffSection> = Vec::new();
        for row in rows {
            let file_path = match row {
                GitDiffRow::Line(index) => lines
                    .get(*index as usize)
                    .and_then(Option::<&str>::from)
                    .map(str::to_string),
                GitDiffRow::Gap { .. } => None,
            };
            if let Some(file_path) = file_path {
                let fingerprint = fingerprints.0.get(&file_path).copied();
                let mut section = DiffSection::from((Some(file_path), fingerprint));
                let range = Range::from(*row);
                section.source_start = range.start;
                section.source_end = range.end;
                grouped.push(section);
                continue;
            }
            if grouped.is_empty() {
                let mut section = DiffSection::from((None, None));
                section.source_start = Range::from(*row).start;
                grouped.push(section);
            }
            if let Some(section) = grouped.last_mut() {
                let hunk_control = match row {
                    GitDiffRow::Line(index) => {
                        hunk_controls
                            && lines
                                .get(*index as usize)
                                .and_then(|line| line.hunk)
                                .is_some_and(|hunk| {
                                    lines.get(*index as usize + 1).and_then(|next| next.hunk)
                                        != Some(hunk)
                                })
                    }
                    GitDiffRow::Gap { .. } => false,
                };
                section.extend([(*row, hunk_control)]);
            }
        }
        if expected_paths.is_empty() {
            return Self { sections: grouped };
        }
        let mut loaded = HashMap::new();
        let mut loaded_order = Vec::new();
        let mut loose = Vec::new();
        for section in grouped {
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
                    .unwrap_or_else(|| DiffSection::from(path.clone())),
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

#[cfg(test)]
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

impl
    From<(
        &mut DiffLayoutCache,
        Option<&GitDiffViewport>,
        &[GitDiffRow],
        &[String],
        &DiffFingerprints,
        Option<u32>,
        bool,
    )> for DiffLayoutRevision
{
    fn from(
        (cache, viewport, rows, expected_paths, fingerprints, rows_from, hunk_controls): (
            &mut DiffLayoutCache,
            Option<&GitDiffViewport>,
            &[GitDiffRow],
            &[String],
            &DiffFingerprints,
            Option<u32>,
            bool,
        ),
    ) -> Self {
        let Some(viewport) = viewport else {
            if !cache.has_viewport
                && cache.expected_paths == expected_paths
                && cache.hunk_controls == hunk_controls
            {
                return Self {
                    version: cache.version,
                    changed_from: cache.changed_from,
                };
            }
            let pending = DiffLayout::from((
                &[][..],
                &[][..],
                expected_paths,
                fingerprints,
                hunk_controls,
            ));
            if cache.layout.sections != pending.sections {
                cache.layout = pending;
                cache.changed_from = 0;
                cache.version = cache.version.wrapping_add(1).max(1);
            }
            cache.hunk_controls = hunk_controls;
            cache.generation = 0;
            cache.has_viewport = false;
            cache.revision = 0;
            cache.first_line = 0;
            cache.expected_paths.clear();
            cache.expected_paths.extend_from_slice(expected_paths);
            return Self {
                version: cache.version,
                changed_from: cache.changed_from,
            };
        };
        if cache.has_viewport
            && cache.generation == viewport.generation
            && cache.revision == viewport.revision
            && cache.first_line == viewport.first_line
            && cache.expected_paths == expected_paths
            && cache.hunk_controls == hunk_controls
            && rows_from.is_some()
        {
            return Self {
                version: cache.version,
                changed_from: cache.changed_from,
            };
        }
        let append_rows_from = rows_from.filter(|_| {
            cache.has_viewport
                && cache.generation == viewport.generation
                && cache.first_line == viewport.first_line
                && viewport.revision > cache.revision
                && cache.expected_paths == expected_paths
                && cache.hunk_controls == hunk_controls
        });
        cache.changed_from = if let Some(rows_from) = append_rows_from {
            Self::from((
                &mut cache.layout,
                viewport.lines.as_slice(),
                rows,
                expected_paths,
                fingerprints,
                rows_from,
                hunk_controls,
            ))
            .changed_from
        } else {
            cache.layout = DiffLayout::from((
                viewport.lines.as_slice(),
                rows,
                expected_paths,
                fingerprints,
                hunk_controls,
            ));
            0
        };
        cache.hunk_controls = hunk_controls;
        cache.generation = viewport.generation;
        cache.has_viewport = true;
        cache.revision = viewport.revision;
        cache.first_line = viewport.first_line;
        cache.expected_paths.clear();
        cache.expected_paths.extend_from_slice(expected_paths);
        cache.version = cache.version.wrapping_add(1).max(1);
        Self {
            version: cache.version,
            changed_from: cache.changed_from,
        }
    }
}

#[cfg(test)]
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
        DiffLayoutRevision::from((
            self,
            viewport,
            rows,
            expected_paths,
            fingerprints,
            rows_from,
            hunk_controls,
        ))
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

impl From<(Option<String>, Option<DiffFingerprint>)> for DiffSection {
    fn from((file_path, fingerprint): (Option<String>, Option<DiffFingerprint>)) -> Self {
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
}

impl From<String> for DiffSection {
    fn from(file_path: String) -> Self {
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
}

impl Extend<(GitDiffRow, bool)> for DiffSection {
    fn extend<T: IntoIterator<Item = (GitDiffRow, bool)>>(&mut self, iter: T) {
        for (row, hunk_control) in iter {
            let base = self.row_offsets.last().copied().unwrap_or_default();
            self.rows.push(row);
            self.row_offsets
                .push(base + f64::from(DiffRowHeight(row, hunk_control)));
            self.source_end = self.source_end.max(Range::from(row).end);
        }
    }
}

#[cfg(test)]
impl DiffSection {
    pub(super) fn new(file_path: Option<String>, fingerprint: Option<DiffFingerprint>) -> Self {
        Self::from((file_path, fingerprint))
    }

    pub(super) fn placeholder(file_path: String) -> Self {
        Self::from(file_path)
    }

    pub(super) fn push(&mut self, row: GitDiffRow, hunk_control: bool) {
        self.extend([(row, hunk_control)]);
    }
}
