use std::path::{Path, PathBuf};

use vmux_project::search::{FileWalkConfig, FuzzyMatcher, WorkspaceFileIndex, WorkspaceFileSearch};

use crate::event::{ChatMediaEntries, ChatMediaEntry};

const MAX_RESULTS: usize = 100;
const MAX_SCAN: usize = 100_000;

#[derive(Clone)]
pub(crate) struct ComposerFileQuery {
    pub(super) request_id: u64,
    pub(super) root: PathBuf,
    pub(super) query: String,
}

impl From<ComposerFileQuery> for ChatMediaEntries {
    fn from(query: ComposerFileQuery) -> Self {
        let decoded = percent_encoding::percent_decode_str(&query.query)
            .decode_utf8_lossy()
            .trim_start_matches("./")
            .to_string();
        let index = WorkspaceFileIndex::from((
            query.root.as_path(),
            FileWalkConfig {
                max_entries: Some(MAX_SCAN),
                ..FileWalkConfig::default()
            },
        ));
        let matcher = FuzzyMatcher::from(decoded.as_str());
        let WorkspaceFileSearch { hits, .. } =
            WorkspaceFileSearch::from((&index, &matcher, MAX_RESULTS));
        let mut entries = Vec::with_capacity(hits.len());
        for (_, item) in hits {
            let path = query.root.join(&item.relative);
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
                String::from(super::AttachmentMedia(&path))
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
        Self {
            request_id: query.request_id,
            query: query.query,
            entries,
        }
    }
}
