use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use super::hydration::ChatAttachmentTask;
use crate::event::{ChatMediaEntries, ChatMediaEntry};

pub(crate) struct ComposerFileQuery {
    root: PathBuf,
    query: String,
}

impl ComposerFileQuery {
    const MAX_RESULTS: usize = 100;
    const MAX_SCAN: usize = 100_000;

    pub(super) fn new(root: PathBuf, query: String) -> Self {
        Self { root, query }
    }

    pub(crate) fn decode_path(value: &str) -> PathBuf {
        let bytes = value.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(high), Some(low)) = (
                    char::from(bytes[index + 1]).to_digit(16),
                    char::from(bytes[index + 2]).to_digit(16),
                )
            {
                decoded.push(((high << 4) | low) as u8);
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        PathBuf::from(String::from_utf8_lossy(&decoded).into_owned())
    }

    pub(super) fn search(self, request_id: u64) -> ChatMediaEntries {
        let query = Self::decode_path(&self.query)
            .to_string_lossy()
            .trim_start_matches("./")
            .to_ascii_lowercase();
        let mut hits = Vec::new();
        for (path, relative, is_dir) in
            crate::driver::media::MediaFsIo::walk_composer_files(&self.root, Self::MAX_SCAN)
        {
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
            request_id,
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
            ChatAttachmentTask::mime(&self.path)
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
