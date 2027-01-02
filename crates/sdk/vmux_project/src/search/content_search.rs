use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ignore::WalkBuilder;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use super::FileWalkConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentSearchError {
    EmptyQuery,
    InvalidPattern(String),
}

impl fmt::Display for ContentSearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyQuery => f.write_str("content search query is empty"),
            Self::InvalidPattern(error) => write!(f, "invalid content search pattern: {error}"),
        }
    }
}

impl Error for ContentSearchError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchConfig {
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub max_matches: usize,
    pub max_matches_per_file: usize,
    pub max_file_bytes: u64,
    pub max_files_scanned: usize,
    pub max_preview_chars: usize,
    pub walk: FileWalkConfig,
}

impl Default for ContentSearchConfig {
    fn default() -> Self {
        let max_file_bytes = 2 * 1024 * 1024;
        Self {
            regex: false,
            case_sensitive: false,
            whole_word: false,
            max_matches: 500,
            max_matches_per_file: 40,
            max_file_bytes,
            max_files_scanned: 40_000,
            max_preview_chars: 240,
            walk: FileWalkConfig {
                include_dirs: false,
                max_entries: None,
                max_filesize: Some(max_file_bytes),
                ..FileWalkConfig::default()
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchMatch {
    pub line: u32,
    pub col: u32,
    pub end_col: u32,
    pub preview: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchFile {
    pub path: PathBuf,
    pub matches: Vec<ContentSearchMatch>,
    pub capped: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentSearchResult {
    pub root: PathBuf,
    pub files: Vec<ContentSearchFile>,
    pub capped: bool,
    pub canceled: bool,
}

const BINARY_SNIFF_BYTES: usize = 8 * 1024;

impl TryFrom<(&Regex, usize, &Path, &str, usize, &AtomicBool)> for ContentSearchFile {
    type Error = ();

    fn try_from(
        (pattern, max_preview_chars, path, text, limit, cancel): (
            &Regex,
            usize,
            &Path,
            &str,
            usize,
            &AtomicBool,
        ),
    ) -> Result<Self, Self::Error> {
        let mut matches = Vec::new();
        let mut capped = false;
        for (index, line) in text.lines().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(());
            }
            let Some(found) = pattern.find(line) else {
                continue;
            };
            if matches.len() >= limit {
                capped = true;
                break;
            }
            let start_idx = line.floor_char_boundary(found.start().min(line.len()));
            let end_idx = line.floor_char_boundary(found.end().min(line.len()));
            let col = line
                .get(..start_idx)
                .unwrap_or_default()
                .encode_utf16()
                .count() as u32;
            let end_col = line
                .get(..end_idx)
                .unwrap_or_default()
                .encode_utf16()
                .count() as u32;
            matches.push(ContentSearchMatch {
                line: index as u32 + 1,
                col,
                end_col,
                preview: line.trim_end().chars().take(max_preview_chars).collect(),
            });
        }
        if matches.is_empty() {
            return Err(());
        }
        Ok(Self {
            path: path.to_path_buf(),
            matches,
            capped,
        })
    }
}

impl From<(&ContentSearch, &AtomicBool)> for ContentSearchResult {
    fn from((search, cancel): (&ContentSearch, &AtomicBool)) -> Self {
        let max_file_bytes = search.config.max_file_bytes;
        let mut files = Vec::new();
        let ContentSearchStream { capped, canceled } = ContentSearchStream::from((
            search,
            cancel,
            |path: &Path| {
                let bytes =
                    Vec::<u8>::try_from(vmux_path::BoundedRegular(path, max_file_bytes)).ok()?;
                let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
                if bytes.get(..sniff_len).is_some_and(|head| head.contains(&0)) {
                    return None;
                }
                String::from_utf8(bytes).ok()
            },
            |file: ContentSearchFile| files.push(file),
        ));
        Self {
            root: search.root.clone(),
            files,
            capped,
            canceled,
        }
    }
}

pub struct ContentSearch {
    pub root: PathBuf,
    pattern: Regex,
    config: ContentSearchConfig,
}

impl TryFrom<(PathBuf, &str, ContentSearchConfig)> for ContentSearch {
    type Error = ContentSearchError;

    fn try_from(
        (root, query, config): (PathBuf, &str, ContentSearchConfig),
    ) -> Result<Self, Self::Error> {
        if query.trim().is_empty() {
            return Err(ContentSearchError::EmptyQuery);
        }
        let mut source = if config.regex {
            query.to_string()
        } else {
            regex::escape(query)
        };
        if config.whole_word {
            let (lead, trail) = if config.regex {
                (true, true)
            } else {
                (
                    matches!(query.chars().next(), Some(ch) if ch.is_alphanumeric() || ch == '_'),
                    matches!(query.chars().next_back(), Some(ch) if ch.is_alphanumeric() || ch == '_'),
                )
            };
            let mut wrapped = String::with_capacity(source.len() + 8);
            if lead {
                wrapped.push_str("\\b");
            }
            wrapped.push_str("(?:");
            wrapped.push_str(&source);
            wrapped.push(')');
            if trail {
                wrapped.push_str("\\b");
            }
            source = wrapped;
        }
        let pattern = RegexBuilder::new(&source)
            .case_insensitive(!config.case_sensitive)
            .size_limit(1 << 20)
            .build()
            .map_err(|error| ContentSearchError::InvalidPattern(error.to_string()))?;
        Ok(Self {
            root,
            pattern,
            config,
        })
    }
}

pub struct ContentSearchStream {
    pub capped: bool,
    pub canceled: bool,
}

impl<R, F> From<(&ContentSearch, &AtomicBool, R, F)> for ContentSearchStream
where
    R: FnMut(&Path) -> Option<String>,
    F: FnMut(ContentSearchFile),
{
    fn from(
        (search, cancel, mut read_text, mut on_file): (&ContentSearch, &AtomicBool, R, F),
    ) -> Self {
        let (mut found, mut scanned, mut capped, mut canceled) = (0usize, 0usize, false, false);
        let walk_config = FileWalkConfig {
            include_dirs: false,
            max_filesize: search
                .config
                .walk
                .max_filesize
                .or(Some(search.config.max_file_bytes)),
            ..search.config.walk
        };
        let mut builder = WalkBuilder::new(&search.root);
        builder
            .hidden(walk_config.hidden)
            .parents(walk_config.respect_gitignore)
            .git_ignore(walk_config.respect_gitignore)
            .git_global(walk_config.respect_gitignore)
            .git_exclude(walk_config.respect_gitignore)
            .ignore(walk_config.respect_gitignore)
            .follow_links(walk_config.follow_links)
            .max_depth(walk_config.max_depth)
            .max_filesize(walk_config.max_filesize);
        for entry in builder.build() {
            if cancel.load(Ordering::Relaxed) {
                canceled = true;
                break;
            }
            if found >= search.config.max_matches || scanned >= search.config.max_files_scanned {
                capped = true;
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            scanned += 1;
            let Some(text) = read_text(entry.path()) else {
                continue;
            };
            let budget =
                (search.config.max_matches - found).min(search.config.max_matches_per_file);
            let Ok(file) = ContentSearchFile::try_from((
                &search.pattern,
                search.config.max_preview_chars,
                entry.path(),
                text.as_str(),
                budget,
                cancel,
            )) else {
                if cancel.load(Ordering::Relaxed) {
                    canceled = true;
                    break;
                }
                continue;
            };
            found += file.matches.len();
            on_file(file);
        }
        Self { capped, canceled }
    }
}
