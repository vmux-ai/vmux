use std::collections::{HashMap, HashSet};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Utc};
use serde::Deserialize;

use super::RolloutActivity;
use crate::host::external::{BoundedLines, PromptText, Timestamp};
use crate::platform::{AcpPlatform, Host};

const MAX_SESSION_DEPTH: usize = 8;
const MAX_SESSION_ENTRIES: usize = 100_000;
const MAX_SESSION_FILES: usize = 50_000;

#[derive(Deserialize)]
struct CodexIndexLine {
    id: String,
    thread_name: String,
    updated_at: String,
}

pub(super) struct CodexIndexed {
    pub title: String,
    pub updated_at: i64,
}

#[derive(Deserialize)]
struct CodexMetaLine {
    payload: CodexMetaPayload,
}

#[derive(Deserialize)]
struct CodexMetaPayload {
    session_id: String,
    timestamp: String,
    cwd: String,
}

pub(super) struct CodexMeta {
    pub cwd: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub(super) struct RolloutLocator<'a> {
    pub sessions: &'a Path,
}

impl RolloutLocator<'_> {
    pub(super) fn locate(&self, sid: &str, created_at: i64) -> Result<Option<PathBuf>, String> {
        let Some(created_at) = chrono::DateTime::<Utc>::from_timestamp_millis(created_at) else {
            return Ok(None);
        };
        let suffix = format!("-{sid}.jsonl");
        for offset in [-1, 0, 1] {
            let Some(date) = created_at
                .date_naive()
                .checked_add_signed(Duration::days(offset))
            else {
                continue;
            };
            let directory = self
                .sessions
                .join(format!("{:04}", date.year()))
                .join(format!("{:02}", date.month()))
                .join(format!("{:02}", date.day()));
            let metadata = match Host::symlink_metadata(&directory) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            let entries = Host::read_dir(&directory).map_err(|error| error.to_string())?;
            for entry in entries {
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if !kind.is_file() || kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                let matches = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&suffix));
                if !matches {
                    continue;
                }
                let file = Host::open_readonly(&path).map_err(|error| error.to_string())?;
                let Some(line) = BoundedLines::new(BufReader::new(file)).next() else {
                    continue;
                };
                let Ok(meta) = serde_json::from_str::<CodexMetaLine>(&line) else {
                    continue;
                };
                if meta.payload.session_id == sid {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }
}

pub(super) struct CachedRollouts<'a> {
    pub sessions: &'a Path,
    pub hints: &'a HashMap<String, i64>,
}

impl CachedRollouts<'_> {
    pub(super) fn find(
        &self,
        indexed: &HashMap<String, CodexIndexed>,
    ) -> Result<HashMap<String, i64>, String> {
        let mut directories = HashMap::<PathBuf, HashSet<String>>::new();
        let mut unresolved = HashSet::new();
        for id in indexed.keys() {
            let Some(created_at) = self.hints.get(id) else {
                continue;
            };
            let Some(created_at) = chrono::DateTime::<Utc>::from_timestamp_millis(*created_at)
            else {
                continue;
            };
            unresolved.insert(id.clone());
            for offset in [-1, 0, 1] {
                let Some(date) = created_at
                    .date_naive()
                    .checked_add_signed(Duration::days(offset))
                else {
                    continue;
                };
                let directory = self
                    .sessions
                    .join(format!("{:04}", date.year()))
                    .join(format!("{:02}", date.month()))
                    .join(format!("{:02}", date.day()));
                directories.entry(directory).or_default().insert(id.clone());
            }
        }
        let mut found = HashMap::new();
        let mut entries_seen = 0usize;
        let mut files = 0usize;
        'walk: for (directory, expected) in directories {
            let mut remaining = expected
                .iter()
                .filter(|id| unresolved.contains(*id))
                .count();
            if remaining == 0 {
                continue;
            }
            let metadata = match Host::symlink_metadata(&directory) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            if !metadata.file_type().is_dir() {
                continue;
            }
            let entries = match Host::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            for entry in entries {
                let entry = entry.map_err(|error| error.to_string())?;
                entries_seen += 1;
                if entries_seen > MAX_SESSION_ENTRIES {
                    break 'walk;
                }
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if !kind.is_file() || kind.is_symlink() {
                    continue;
                }
                files += 1;
                if files > MAX_SESSION_FILES {
                    break 'walk;
                }
                let path = entry.path();
                let Some(activity) = RolloutActivity::read(&path) else {
                    continue;
                };
                if expected.contains(activity.sid()) {
                    let id = activity.sid().to_string();
                    if unresolved.remove(&id) {
                        found.insert(id, activity.updated_at().0);
                        remaining -= 1;
                        if unresolved.is_empty() {
                            break 'walk;
                        }
                        if remaining == 0 {
                            break;
                        }
                    }
                }
            }
        }
        Ok(found)
    }
}

pub(super) struct SessionIndex<'a>(pub(super) &'a Path);

impl SessionIndex<'_> {
    pub(super) fn read(&self) -> Result<HashMap<String, CodexIndexed>, String> {
        let file = match Host::open_readonly(self.0) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(HashMap::new());
            }
            Err(error) => return Err(error.to_string()),
        };
        let mut indexed = HashMap::<String, CodexIndexed>::new();
        for line in BoundedLines::new(BufReader::new(file)) {
            let Ok(entry) = serde_json::from_str::<CodexIndexLine>(&line) else {
                continue;
            };
            if entry.id.trim().is_empty() {
                continue;
            }
            let updated_at = Timestamp::parse(&entry.updated_at);
            let candidate = CodexIndexed {
                title: PromptText::compact(&entry.thread_name),
                updated_at,
            };
            match indexed.get(&entry.id) {
                Some(current) if current.updated_at > candidate.updated_at => {}
                _ => {
                    indexed.insert(entry.id, candidate);
                }
            }
        }
        Ok(indexed)
    }
}

pub(super) struct RolloutScanner<'a> {
    pub sessions: &'a Path,
    pub hints: &'a HashMap<String, i64>,
}

impl RolloutScanner<'_> {
    pub(super) fn metadata(
        &self,
        indexed: &HashMap<String, CodexIndexed>,
    ) -> Result<HashMap<String, CodexMeta>, String> {
        let mut metadata = HashMap::new();
        let mut missing = indexed.keys().cloned().collect::<HashSet<_>>();
        let cached_rollouts = CachedRollouts {
            sessions: self.sessions,
            hints: self.hints,
        }
        .find(indexed)?;
        for id in indexed.keys() {
            let Some(updated_at) = cached_rollouts.get(id) else {
                continue;
            };
            metadata.insert(
                id.clone(),
                CodexMeta {
                    cwd: String::new(),
                    created_at: 0,
                    updated_at: *updated_at,
                },
            );
            missing.remove(id);
        }
        if missing.is_empty() {
            return Ok(metadata);
        }
        let Ok(root) = self.sessions.canonicalize() else {
            return Ok(metadata);
        };
        let mut directories = vec![(root, 0usize)];
        let mut entries_seen = 0usize;
        let mut files = 0usize;
        'walk: while let Some((directory, depth)) = directories.pop() {
            let Ok(entries) = Host::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                entries_seen += 1;
                if entries_seen > MAX_SESSION_ENTRIES {
                    break 'walk;
                }
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    if depth < MAX_SESSION_DEPTH {
                        directories.push((path, depth + 1));
                    }
                    continue;
                }
                if !kind.is_file()
                    || path.extension().and_then(|extension| extension.to_str()) != Some("jsonl")
                {
                    continue;
                }
                files += 1;
                if files > MAX_SESSION_FILES {
                    break 'walk;
                }
                let Some((sid, meta)) = RolloutMetaReader(&path).read(&missing) else {
                    continue;
                };
                metadata.insert(sid.clone(), meta);
                missing.remove(&sid);
                if missing.is_empty() {
                    break 'walk;
                }
            }
        }
        Ok(metadata)
    }
}

struct RolloutMetaReader<'a>(&'a Path);

impl RolloutMetaReader<'_> {
    fn read(&self, missing: &HashSet<String>) -> Option<(String, CodexMeta)> {
        let activity = RolloutActivity::read(self.0)?;
        if !missing.contains(activity.sid()) {
            return None;
        }
        let file = Host::open_readonly(self.0).ok()?;
        let line = BoundedLines::new(BufReader::new(file)).next()?;
        let envelope = serde_json::from_str::<CodexMetaLine>(&line).ok()?;
        if envelope.payload.session_id != activity.sid() || envelope.payload.cwd.trim().is_empty() {
            return None;
        }
        Some((
            activity.sid().to_string(),
            CodexMeta {
                cwd: envelope.payload.cwd,
                created_at: Timestamp::parse(&envelope.payload.timestamp),
                updated_at: activity.updated_at().0,
            },
        ))
    }
}
