use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use vmux_job::Job;

use crate::event::{ChatMediaEntries, ChatMediaEntry};

#[derive(Clone)]
pub(crate) struct ComposerFileQuery {
    request_id: u64,
    root: PathBuf,
    query: String,
}

impl ComposerFileQuery {
    const MAX_RESULTS: usize = 100;
    const MAX_SCAN: usize = 100_000;

    pub(super) fn new(request_id: u64, root: PathBuf, query: String) -> Self {
        Self {
            request_id,
            root,
            query,
        }
    }

    fn walk(&self) -> Vec<(PathBuf, String, bool)> {
        let mut results = Vec::new();
        let walk = WalkBuilder::new(&self.root)
            .hidden(true)
            .parents(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .follow_links(false)
            .build();
        for entry in walk.take(Self::MAX_SCAN) {
            let Ok(entry) = entry else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let Some(kind) = entry.file_type() else {
                continue;
            };
            let Ok(relative) = entry.path().strip_prefix(&self.root) else {
                continue;
            };
            results.push((
                entry.path().to_path_buf(),
                relative.to_string_lossy().into_owned(),
                kind.is_dir(),
            ));
        }
        results
    }
}

impl Job for ComposerFileQuery {
    type Output = ChatMediaEntries;

    fn run(self) -> Self::Output {
        let query = percent_encoding::percent_decode_str(&self.query)
            .decode_utf8_lossy()
            .trim_start_matches("./")
            .to_ascii_lowercase();
        let mut hits = Vec::new();
        for (path, relative, is_dir) in self.walk() {
            let Some(rank) = ComposerFileHit::rank(&relative, is_dir, &query) else {
                continue;
            };
            hits.push(ComposerFileHit {
                path,
                relative,
                is_dir,
                rank,
            });
        }
        hits.sort_by(ComposerFileHit::compare);
        hits.truncate(Self::MAX_RESULTS);
        let mut entries = Vec::with_capacity(hits.len());
        for hit in hits {
            entries.push(hit.entry());
        }
        ChatMediaEntries {
            request_id: self.request_id,
            query: self.query,
            entries,
        }
    }
}

struct ComposerFileHit {
    path: PathBuf,
    relative: String,
    is_dir: bool,
    rank: u8,
}

impl ComposerFileHit {
    fn rank(relative: &str, is_dir: bool, query: &str) -> Option<u8> {
        if query.is_empty() {
            return Some(0);
        }
        let relative = relative.to_ascii_lowercase();
        let name = Path::new(&relative)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(relative.as_str());
        if name == query {
            return Some(0);
        }
        if name.starts_with(query) {
            return Some(1);
        }
        if relative.starts_with(query) {
            return Some(2);
        }
        if name.contains(query) {
            return Some(3);
        }
        if relative.contains(query) {
            return Some(4);
        }
        Self::subsequence(&relative, query).then_some(if is_dir { 5 } else { 6 })
    }

    fn subsequence(value: &str, query: &str) -> bool {
        let mut query = query.chars();
        let Some(mut wanted) = query.next() else {
            return true;
        };
        for character in value.chars() {
            if character != wanted {
                continue;
            }
            let Some(next) = query.next() else {
                return true;
            };
            wanted = next;
        }
        false
    }

    fn compare(left: &Self, right: &Self) -> Ordering {
        left.rank
            .cmp(&right.rank)
            .then_with(|| {
                left.relative
                    .matches('/')
                    .count()
                    .cmp(&right.relative.matches('/').count())
            })
            .then_with(|| right.is_dir.cmp(&left.is_dir))
            .then_with(|| {
                left.relative
                    .to_lowercase()
                    .cmp(&right.relative.to_lowercase())
            })
    }

    fn entry(self) -> ChatMediaEntry {
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.relative.clone());
        let parent = Path::new(&self.relative)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mime_type = if self.is_dir {
            String::new()
        } else {
            super::AttachmentMedia(&self.path).mime()
        };
        ChatMediaEntry {
            path: self.path.to_string_lossy().into_owned(),
            name,
            parent,
            mime_type,
            is_dir: self.is_dir,
            preview_data_url: String::new(),
        }
    }
}
