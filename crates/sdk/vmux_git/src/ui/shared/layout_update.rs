use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::event::{DiffKind, DiffLine, GitDiffRow, GitDiffViewport};

use super::layout::{DiffLayout, DiffLayoutRevision, DiffSection};

impl
    From<(
        &mut DiffLayout,
        &[DiffLine],
        &[GitDiffRow],
        &[String],
        &DiffFingerprints,
        u32,
        bool,
    )> for DiffLayoutRevision
{
    fn from(
        (layout, lines, rows, expected_paths, fingerprints, rows_from, hunk_controls): (
            &mut DiffLayout,
            &[DiffLine],
            &[GitDiffRow],
            &[String],
            &DiffFingerprints,
            u32,
            bool,
        ),
    ) -> Self {
        let mut affected = layout
            .sections
            .iter()
            .enumerate()
            .filter(|(_, section)| !section.placeholder && section.source_end > rows_from)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if affected.is_empty()
            && let Some((index, _)) = layout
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
            .filter_map(|index| layout.sections.get(*index))
            .map(|section| section.source_start)
            .min()
            .unwrap_or(rows_from);
        let expected = expected_paths.iter().cloned().collect::<HashSet<_>>();
        let mut changed_from = layout.sections.len();
        affected.sort_unstable();
        for index in affected.into_iter().rev() {
            changed_from = changed_from.min(index);
            let kept = layout.sections[index].file_path.take();
            match kept.filter(|path| expected.contains(path)) {
                Some(path) => layout.sections[index] = DiffSection::from(path),
                None => drop(layout.sections.remove(index)),
            }
        }
        let first = rows.partition_point(|row| row.end() <= rebuild_source);
        let tail = DiffLayout::from((lines, &rows[first..], &[][..], fingerprints, hunk_controls))
            .sections;
        for section in tail {
            if let Some(path) = section.file_path.as_ref() {
                let index = layout
                    .sections
                    .iter()
                    .position(|current| current.file_path.as_ref() == Some(path));
                match index {
                    Some(index) => {
                        changed_from = changed_from.min(index);
                        layout.sections[index] = section;
                    }
                    None => {
                        changed_from = changed_from.min(layout.sections.len());
                        layout.sections.push(section);
                    }
                }
            } else if let Some(index) = layout
                .sections
                .iter()
                .position(|current| current.file_path.is_none())
            {
                changed_from = changed_from.min(index);
                layout.sections[index] = section;
            } else {
                changed_from = 0;
                layout.sections.insert(0, section);
            }
        }
        Self {
            version: 0,
            changed_from,
        }
    }
}

impl DiffLayout {
    pub(super) fn file_paths(&self) -> impl Iterator<Item = &str> {
        self.sections
            .iter()
            .filter(|section| !section.placeholder)
            .filter_map(|section| section.file_path.as_deref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DiffFingerprint(u64);

#[derive(Clone, Default, PartialEq)]
pub(super) struct DiffFingerprints(pub(super) HashMap<String, DiffFingerprint>);

#[cfg(test)]
impl DiffFingerprints {
    pub(super) fn of(lines: &[DiffLine]) -> Self {
        let viewport = GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: lines.len() as u32,
            has_more: false,
            lines: lines.to_vec(),
            markers: Vec::new(),
            error: String::new(),
        };
        let mut cache = DiffDerivedCache::default();
        let _ = DiffDerived::from((&mut cache, Some(&viewport), None));
        cache.fingerprints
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

impl From<(&mut DiffDerivedCache, Option<&GitDiffViewport>, Option<u32>)> for DiffDerived {
    fn from(
        (cache, viewport, rows_from): (
            &mut DiffDerivedCache,
            Option<&GitDiffViewport>,
            Option<u32>,
        ),
    ) -> Self {
        let Some(viewport) = viewport else {
            *cache = DiffDerivedCache::default();
            return Self { gutter_width: 3 };
        };
        let lines = &viewport.lines;
        let replace = cache.generation != viewport.generation
            || cache.first_line != viewport.first_line
            || cache.processed > lines.len()
            || (cache.revision != viewport.revision && rows_from.is_none());
        if replace {
            *cache = DiffDerivedCache {
                generation: viewport.generation,
                revision: viewport.revision,
                first_line: viewport.first_line,
                ..Default::default()
            };
        }
        if cache.processed < lines.len() {
            for line in &lines[cache.processed..] {
                if let Some(path) = line.file_path() {
                    if let Some((prev_path, hasher)) = cache.current_fingerprint.take() {
                        cache
                            .fingerprints
                            .0
                            .insert(prev_path, DiffFingerprint(hasher.finish()));
                    }
                    cache.current_fingerprint = Some((path.to_string(), DefaultHasher::new()));
                }
                if let Some((_, hasher)) = cache.current_fingerprint.as_mut() {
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
                cache.max_line = cache
                    .max_line
                    .max(line.old_no.unwrap_or_default())
                    .max(line.new_no.unwrap_or_default());
            }
            cache.processed = lines.len();
        }
        cache.revision = viewport.revision;
        if let Some((path, hasher)) = cache.current_fingerprint.as_ref() {
            cache
                .fingerprints
                .0
                .insert(path.clone(), DiffFingerprint(hasher.clone().finish()));
        }
        Self {
            gutter_width: cache.max_line.max(1).to_string().len().max(3),
        }
    }
}

#[cfg(test)]
impl DiffDerivedCache {
    pub(super) fn update(
        &mut self,
        viewport: Option<&GitDiffViewport>,
        rows_from: Option<u32>,
    ) -> DiffDerived {
        DiffDerived::from((self, viewport, rows_from))
    }
}

#[derive(Clone, Default)]
pub(super) struct ViewedFiles(pub(super) HashMap<String, DiffFingerprint>);

impl ViewedFiles {
    pub(super) fn count<'a>(&self, identity: &str, paths: impl Iterator<Item = &'a str>) -> usize {
        paths
            .filter(|path| {
                let key = format!("{identity}\0{path}");
                self.0.contains_key(&key)
            })
            .count()
    }

    #[cfg(test)]
    pub(super) fn contains(&self, key: &str, fingerprint: Option<DiffFingerprint>) -> bool {
        fingerprint.is_some_and(|fingerprint| self.0.get(key) == Some(&fingerprint))
    }

    #[cfg(test)]
    pub(super) fn insert(&mut self, key: String, fingerprint: Option<DiffFingerprint>) {
        if let Some(fingerprint) = fingerprint {
            self.0.insert(key, fingerprint);
        }
    }

    pub(super) fn toggle(
        &mut self,
        key: String,
        fingerprint: Option<DiffFingerprint>,
        checked: bool,
        collapsed: &mut HashSet<String>,
    ) {
        if checked {
            if let Some(fingerprint) = fingerprint {
                self.0.insert(key.clone(), fingerprint);
            }
            collapsed.insert(key);
        } else {
            self.0.remove(&key);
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
