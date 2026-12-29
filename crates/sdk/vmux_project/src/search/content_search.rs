use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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

pub struct ContentSearch {
    root: PathBuf,
    pattern: Regex,
    config: ContentSearchConfig,
}

impl ContentSearch {
    pub fn compile(
        root: PathBuf,
        query: &str,
        config: ContentSearchConfig,
    ) -> Result<Self, ContentSearchError> {
        let pattern = SearchPattern(query).compile(config)?;
        Ok(Self {
            root,
            pattern,
            config,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn run(&self, cancel: &AtomicBool) -> ContentSearchResult {
        let max_file_bytes = self.config.max_file_bytes;
        self.run_with_reader(cancel, |path| {
            LineScanner::read_utf8_text(path, max_file_bytes)
        })
    }

    pub fn run_with_reader(
        &self,
        cancel: &AtomicBool,
        read_text: impl FnMut(&Path) -> Option<String>,
    ) -> ContentSearchResult {
        let mut files = Vec::new();
        let (capped, canceled) = self.stream_with_reader(cancel, read_text, |file| {
            files.push(file);
        });
        ContentSearchResult {
            root: self.root.clone(),
            files,
            capped,
            canceled,
        }
    }

    pub fn stream_with_reader(
        &self,
        cancel: &AtomicBool,
        mut read_text: impl FnMut(&Path) -> Option<String>,
        mut on_file: impl FnMut(ContentSearchFile),
    ) -> (bool, bool) {
        let (mut found, mut scanned, mut capped, mut canceled) = (0usize, 0usize, false, false);
        let walk_config = FileWalkConfig {
            include_dirs: false,
            max_filesize: self
                .config
                .walk
                .max_filesize
                .or(Some(self.config.max_file_bytes)),
            ..self.config.walk
        };
        let scanner = LineScanner {
            pattern: &self.pattern,
            max_preview_chars: self.config.max_preview_chars,
        };
        for entry in walk_config.build_walker(&self.root) {
            if cancel.load(Ordering::Relaxed) {
                canceled = true;
                break;
            }
            if found >= self.config.max_matches || scanned >= self.config.max_files_scanned {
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
            let budget = (self.config.max_matches - found).min(self.config.max_matches_per_file);
            let Some(file) = scanner.scan(entry.path(), &text, budget, cancel) else {
                if cancel.load(Ordering::Relaxed) {
                    canceled = true;
                    break;
                }
                continue;
            };
            found += file.matches.len();
            on_file(file);
        }
        (capped, canceled)
    }
}

struct LineScanner<'a> {
    pattern: &'a Regex,
    max_preview_chars: usize,
}

impl LineScanner<'_> {
    const BINARY_SNIFF_BYTES: usize = 8 * 1024;

    fn read_utf8_text(path: &Path, max_bytes: u64) -> Option<String> {
        let bytes = vmux_path::BoundedFile::read_regular(path, max_bytes).ok()?;
        let sniff_len = bytes.len().min(Self::BINARY_SNIFF_BYTES);
        if bytes.get(..sniff_len).is_some_and(|head| head.contains(&0)) {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    fn scan(
        &self,
        path: &Path,
        text: &str,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Option<ContentSearchFile> {
        let mut matches = Vec::new();
        let mut capped = false;
        for (index, line) in text.lines().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some(found) = self.pattern.find(line) else {
                continue;
            };
            if matches.len() >= limit {
                capped = true;
                break;
            }
            matches.push(ContentSearchMatch {
                line: index as u32 + 1,
                col: Self::utf16_col(line, found.start()),
                end_col: Self::utf16_col(line, found.end()),
                preview: line
                    .trim_end()
                    .chars()
                    .take(self.max_preview_chars)
                    .collect(),
            });
        }
        if matches.is_empty() {
            return None;
        }
        Some(ContentSearchFile {
            path: path.to_path_buf(),
            matches,
            capped,
        })
    }

    fn utf16_col(line: &str, byte: usize) -> u32 {
        let index = line.floor_char_boundary(byte.min(line.len()));
        line.get(..index).unwrap_or_default().encode_utf16().count() as u32
    }
}

struct SearchPattern<'a>(&'a str);

impl SearchPattern<'_> {
    fn compile(self, config: ContentSearchConfig) -> Result<Regex, ContentSearchError> {
        if self.0.trim().is_empty() {
            return Err(ContentSearchError::EmptyQuery);
        }
        let mut source = if config.regex {
            self.0.to_string()
        } else {
            regex::escape(self.0)
        };
        if config.whole_word {
            source = Self::whole_word(&source, (!config.regex).then_some(self.0));
        }
        RegexBuilder::new(&source)
            .case_insensitive(!config.case_sensitive)
            .size_limit(1 << 20)
            .build()
            .map_err(|error| ContentSearchError::InvalidPattern(error.to_string()))
    }

    fn whole_word(source: &str, literal: Option<&str>) -> String {
        let (lead, trail) = match literal {
            None => (true, true),
            Some(query) => (
                Self::word_edge(query.chars().next()),
                Self::word_edge(query.chars().next_back()),
            ),
        };
        let mut pattern = String::with_capacity(source.len() + 8);
        if lead {
            pattern.push_str("\\b");
        }
        pattern.push_str("(?:");
        pattern.push_str(source);
        pattern.push(')');
        if trail {
            pattern.push_str("\\b");
        }
        pattern
    }

    fn word_edge(edge: Option<char>) -> bool {
        matches!(edge, Some(ch) if ch.is_alphanumeric() || ch == '_')
    }
}
