use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};

use super::fuzzy::CharMask;
use super::{FuzzyMatch, FuzzyMatcher};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileWalkConfig {
    pub hidden: bool,
    pub respect_gitignore: bool,
    pub follow_links: bool,
    pub include_dirs: bool,
    pub max_entries: Option<usize>,
    pub max_depth: Option<usize>,
    pub max_filesize: Option<u64>,
}

impl Default for FileWalkConfig {
    fn default() -> Self {
        Self {
            hidden: true,
            respect_gitignore: true,
            follow_links: false,
            include_dirs: true,
            max_entries: Some(400_000),
            max_depth: None,
            max_filesize: None,
        }
    }
}

pub struct FileWalkMatch(pub PathBuf);

impl<F> TryFrom<(FileWalkConfig, &Path, F)> for FileWalkMatch
where
    F: FnMut(&Path, bool) -> bool,
{
    type Error = ();

    fn try_from(
        (config, root, mut predicate): (FileWalkConfig, &Path, F),
    ) -> Result<Self, Self::Error> {
        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(config.hidden)
            .parents(config.respect_gitignore)
            .git_ignore(config.respect_gitignore)
            .git_global(config.respect_gitignore)
            .git_exclude(config.respect_gitignore)
            .ignore(config.respect_gitignore)
            .follow_links(config.follow_links)
            .max_depth(config.max_depth)
            .max_filesize(config.max_filesize);
        for entry in builder.build() {
            let Ok(entry) = entry else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let Some(kind) = entry.file_type() else {
                continue;
            };
            let is_dir = kind.is_dir();
            if is_dir && !config.include_dirs {
                continue;
            }
            if predicate(entry.path(), is_dir) {
                return Ok(Self(entry.into_path()));
            }
        }
        Err(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedPath {
    pub relative: String,
    pub folded: Option<String>,
    pub mask: u64,
    pub is_dir: bool,
}

impl From<(String, bool)> for IndexedPath {
    fn from((relative, is_dir): (String, bool)) -> Self {
        let lowered = relative.to_lowercase();
        let mask = CharMask::from(lowered.as_str()).0;
        let folded = if lowered == relative {
            None
        } else {
            Some(lowered)
        };
        Self {
            relative,
            folded,
            mask,
            is_dir,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileIndex {
    pub paths: Vec<IndexedPath>,
    pub partial: bool,
    pub canceled: bool,
}

impl From<(&Path, FileWalkConfig, Option<&AtomicBool>)> for WorkspaceFileIndex {
    fn from((root, config, cancel): (&Path, FileWalkConfig, Option<&AtomicBool>)) -> Self {
        let mut index = Self::default();
        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(config.hidden)
            .parents(config.respect_gitignore)
            .git_ignore(config.respect_gitignore)
            .git_global(config.respect_gitignore)
            .git_exclude(config.respect_gitignore)
            .ignore(config.respect_gitignore)
            .follow_links(config.follow_links)
            .max_depth(config.max_depth)
            .max_filesize(config.max_filesize);
        for entry in builder.build() {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                index.canceled = true;
                index.partial = true;
                break;
            }
            if config
                .max_entries
                .is_some_and(|limit| index.paths.len() >= limit)
            {
                index.partial = true;
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let Some(kind) = entry.file_type() else {
                continue;
            };
            let is_dir = kind.is_dir();
            if is_dir && !config.include_dirs {
                continue;
            }
            let Ok(relative) = entry.path().strip_prefix(root) else {
                continue;
            };
            index.paths.push(IndexedPath::from((
                relative.to_string_lossy().into_owned(),
                is_dir,
            )));
        }
        index
    }
}

impl From<(&Path, FileWalkConfig)> for WorkspaceFileIndex {
    fn from((root, config): (&Path, FileWalkConfig)) -> Self {
        Self::from((root, config, None))
    }
}

pub struct WorkspaceFilePush;

impl TryFrom<(&mut WorkspaceFileIndex, String, bool, usize)> for WorkspaceFilePush {
    type Error = ();

    fn try_from(
        (index, relative, is_dir, ceiling): (&mut WorkspaceFileIndex, String, bool, usize),
    ) -> Result<Self, Self::Error> {
        if index.paths.len() >= ceiling {
            index.partial = true;
            return Err(());
        }
        index.paths.push(IndexedPath::from((relative, is_dir)));
        Ok(Self)
    }
}

pub struct WorkspaceFileSearch<'a> {
    pub hits: Vec<(i32, &'a IndexedPath)>,
    pub total: usize,
}

impl<'a> From<(&'a WorkspaceFileIndex, &FuzzyMatcher, usize)> for WorkspaceFileSearch<'a> {
    fn from((index, matcher, max_results): (&'a WorkspaceFileIndex, &FuzzyMatcher, usize)) -> Self {
        let mut best: Vec<(i32, &'a IndexedPath)> =
            Vec::with_capacity(max_results.saturating_add(1));
        let mut seen = 0usize;
        for path in &index.paths {
            let folded = path.folded.as_deref().unwrap_or(path.relative.as_str());
            let Ok(hit) = FuzzyMatch::try_from((matcher, folded, path.mask)) else {
                continue;
            };
            seen += 1;
            if max_results == 0 {
                continue;
            }
            let candidate = (hit.score, path);
            if best.len() == max_results
                && let Some(worst) = best.last()
                && worst
                    .0
                    .cmp(&candidate.0)
                    .then(candidate.1.relative.len().cmp(&worst.1.relative.len()))
                    .then(candidate.1.relative.cmp(&worst.1.relative))
                    .is_ge()
            {
                continue;
            }
            let at = best.partition_point(|held| {
                held.0
                    .cmp(&candidate.0)
                    .then(candidate.1.relative.len().cmp(&held.1.relative.len()))
                    .then(candidate.1.relative.cmp(&held.1.relative))
                    .is_ge()
            });
            best.insert(at, candidate);
            best.truncate(max_results);
        }
        Self {
            hits: best,
            total: seen,
        }
    }
}
