use std::path::{Path, PathBuf};

use vmux_project::search::{FileWalkConfig, FuzzyMatcher, WorkspaceFileIndex};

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

    pub(super) fn execute(self) -> ChatMediaEntries {
        let decoded = percent_encoding::percent_decode_str(&self.query)
            .decode_utf8_lossy()
            .trim_start_matches("./")
            .to_string();
        let index = WorkspaceFileIndex::scan(
            &self.root,
            FileWalkConfig {
                max_entries: Some(Self::MAX_SCAN),
                ..FileWalkConfig::default()
            },
        );
        let matcher = FuzzyMatcher::new(&decoded);
        let (hits, _) = index.search(&matcher, Self::MAX_RESULTS);
        let mut entries = Vec::with_capacity(hits.len());
        for (_, item) in hits {
            let path = self.root.join(&item.relative);
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| item.relative.clone());
            let parent = Path::new(&item.relative)
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mime_type = if item.is_dir {
                String::new()
            } else {
                super::AttachmentMedia(&path).mime()
            };
            entries.push(ChatMediaEntry {
                path: path.to_string_lossy().into_owned(),
                name,
                parent,
                mime_type,
                is_dir: item.is_dir,
                preview_data_url: String::new(),
            });
        }
        ChatMediaEntries {
            request_id: self.request_id,
            query: self.query,
            entries,
        }
    }
}
