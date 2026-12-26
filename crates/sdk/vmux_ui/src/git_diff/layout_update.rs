use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use vmux_api::git::{DiffKind, DiffLine, GitDiffViewport};

use super::layout::DiffLayout;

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
