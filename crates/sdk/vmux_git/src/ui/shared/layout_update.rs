use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::event::{DiffKind, DiffLine, GitDiffRow, GitDiffViewport};

use super::layout::{DiffLayout, DiffSection};

impl DiffLayout {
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
            let path = self.sections[index].file_path.clone();
            if path.as_ref().is_some_and(|path| expected.contains(path)) {
                self.sections[index] = DiffSection::placeholder(path.unwrap());
            } else {
                self.sections.remove(index);
            }
        }
        let first = rows.partition_point(|row| row.end() <= rebuild_source);
        let tail = Self::group_rows(lines, &rows[first..], fingerprints, hunk_controls);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DiffFingerprint(u64);

impl DiffFingerprint {
    fn write(line: &DiffLine, hasher: &mut DefaultHasher) {
        let kind = match line.kind {
            DiffKind::Context => 0_u8,
            DiffKind::Add => 1,
            DiffKind::Remove => 2,
            DiffKind::Hunk => 3,
            DiffKind::Staged => 4,
        };
        kind.hash(hasher);
        line.old_no.hash(hasher);
        line.new_no.hash(hasher);
        line.hunk.hash(hasher);
        for span in &line.spans {
            span.text.hash(hasher);
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffFingerprints(HashMap<String, DiffFingerprint>);

impl DiffFingerprints {
    #[cfg(test)]
    pub(super) fn of(lines: &[DiffLine]) -> Self {
        let mut fingerprints = HashMap::new();
        let mut current: Option<(String, DefaultHasher)> = None;
        for line in lines {
            if let Some(path) = line.file_path() {
                if let Some((path, hasher)) = current.take() {
                    fingerprints.insert(path, DiffFingerprint(hasher.finish()));
                }
                current = Some((path.to_string(), DefaultHasher::new()));
            }
            if let Some((_, hasher)) = current.as_mut() {
                DiffFingerprint::write(line, hasher);
            }
        }
        if let Some((path, hasher)) = current {
            fingerprints.insert(path, DiffFingerprint(hasher.finish()));
        }
        Self(fingerprints)
    }

    pub(super) fn get(&self, path: &str) -> Option<DiffFingerprint> {
        self.0.get(path).copied()
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffDerived {
    pub(super) gutter_width: usize,
}

#[derive(Default)]
pub(super) struct DiffDerivedCache {
    generation: u64,
    revision: u64,
    first_line: u32,
    processed: usize,
    pub(super) fingerprints: DiffFingerprints,
    current_fingerprint: Option<(String, DefaultHasher)>,
    max_line: u32,
}

impl DiffDerivedCache {
    pub(super) fn update(
        &mut self,
        viewport: Option<&GitDiffViewport>,
        rows_from: Option<u32>,
    ) -> DiffDerived {
        let Some(viewport) = viewport else {
            *self = Self::default();
            return DiffDerived { gutter_width: 3 };
        };
        let lines = &viewport.lines;
        let replace = self.generation != viewport.generation
            || self.first_line != viewport.first_line
            || self.processed > lines.len()
            || (self.revision != viewport.revision && rows_from.is_none());
        if replace {
            *self = Self {
                generation: viewport.generation,
                revision: viewport.revision,
                first_line: viewport.first_line,
                ..Default::default()
            };
        }
        if self.processed < lines.len() {
            for line in &lines[self.processed..] {
                if let Some(path) = line.file_path() {
                    self.finish_fingerprint();
                    self.current_fingerprint = Some((path.to_string(), DefaultHasher::new()));
                }
                if let Some((_, hasher)) = self.current_fingerprint.as_mut() {
                    DiffFingerprint::write(line, hasher);
                }
                self.max_line = self
                    .max_line
                    .max(line.old_no.unwrap_or_default())
                    .max(line.new_no.unwrap_or_default());
            }
            self.processed = lines.len();
        }
        self.revision = viewport.revision;
        if let Some((path, hasher)) = self.current_fingerprint.as_ref() {
            self.fingerprints
                .0
                .insert(path.clone(), DiffFingerprint(hasher.clone().finish()));
        }
        DiffDerived {
            gutter_width: self.max_line.max(1).to_string().len().max(3),
        }
    }

    fn finish_fingerprint(&mut self) {
        if let Some((path, hasher)) = self.current_fingerprint.take() {
            self.fingerprints
                .0
                .insert(path, DiffFingerprint(hasher.finish()));
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct ViewedFiles(HashMap<String, DiffFingerprint>);

impl ViewedFiles {
    pub(super) fn count<'a>(&self, identity: &str, paths: impl Iterator<Item = &'a str>) -> usize {
        paths
            .filter(|path| {
                let key = format!("{identity}\0{path}");
                self.0.contains_key(&key)
            })
            .count()
    }

    pub(super) fn contains(&self, key: &str, fingerprint: Option<DiffFingerprint>) -> bool {
        fingerprint.is_some_and(|fingerprint| self.0.get(key) == Some(&fingerprint))
    }

    pub(super) fn insert(&mut self, key: String, fingerprint: Option<DiffFingerprint>) {
        if let Some(fingerprint) = fingerprint {
            self.0.insert(key, fingerprint);
        }
    }

    pub(super) fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }

    pub(super) fn toggle(
        &mut self,
        key: String,
        fingerprint: Option<DiffFingerprint>,
        checked: bool,
        collapsed: &mut HashSet<String>,
    ) {
        if checked {
            self.insert(key.clone(), fingerprint);
            collapsed.insert(key);
        } else {
            self.remove(&key);
            collapsed.remove(&key);
        }
    }

    pub(super) fn reconcile(
        &mut self,
        identity: &str,
        layout: &DiffLayout,
        collapsed: &mut HashSet<String>,
    ) {
        for section in &layout.sections {
            let Some(path) = section.file_path.as_ref() else {
                continue;
            };
            let Some(fingerprint) = section.fingerprint else {
                continue;
            };
            let key = format!("{identity}\0{path}");
            let changed = self
                .0
                .get(&key)
                .is_some_and(|viewed| *viewed != fingerprint);
            if changed {
                self.0.remove(&key);
                collapsed.remove(&key);
            }
        }
    }
}
