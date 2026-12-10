use std::collections::{HashMap, HashSet};
use std::io::BufReader;
use std::path::PathBuf;

use chrono::{Datelike, Duration, Utc};

use super::{CodexIndexLine, CodexIndexed, CodexMeta, CodexMetaLine, Reader};
use crate::driver::fs::ExternalFsIo;
use crate::host::external::codex::RolloutActivity;
use crate::host::external::{BoundedLines, PromptText, Timestamp};

impl Reader {
    pub(super) fn rollout(&self, sid: &str, created_at: i64) -> Result<Option<PathBuf>, String> {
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
            let metadata = match ExternalFsIo::symlink_metadata(&directory) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            let entries = ExternalFsIo::read_dir(&directory).map_err(|error| error.to_string())?;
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
                let file = ExternalFsIo::open(&path).map_err(|error| error.to_string())?;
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

    pub(super) fn indexed(&self) -> Result<HashMap<String, CodexIndexed>, String> {
        let file = match ExternalFsIo::open(&self.index) {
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

    pub(super) fn metadata(
        &self,
        indexed: &HashMap<String, CodexIndexed>,
    ) -> Result<HashMap<String, CodexMeta>, String> {
        let mut metadata = HashMap::new();
        let mut missing = indexed.keys().cloned().collect::<HashSet<_>>();
        let cached_rollouts = self.cached_rollouts(indexed)?;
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
            let Ok(entries) = ExternalFsIo::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                entries_seen += 1;
                if entries_seen > Self::MAX_SESSION_ENTRIES {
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
                    if depth < Self::MAX_SESSION_DEPTH {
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
                if files > Self::MAX_SESSION_FILES {
                    break 'walk;
                }
                let Some(activity) = RolloutActivity::read(&path) else {
                    continue;
                };
                if !missing.contains(activity.sid()) {
                    continue;
                }
                let Ok(file) = ExternalFsIo::open(&path) else {
                    continue;
                };
                let Some(line) = BoundedLines::new(BufReader::new(file)).next() else {
                    continue;
                };
                let Ok(envelope) = serde_json::from_str::<CodexMetaLine>(&line) else {
                    continue;
                };
                if envelope.payload.session_id != activity.sid()
                    || envelope.payload.cwd.trim().is_empty()
                {
                    continue;
                }
                let sid = activity.sid().to_string();
                metadata.insert(
                    sid.clone(),
                    CodexMeta {
                        cwd: envelope.payload.cwd,
                        created_at: Timestamp::parse(&envelope.payload.timestamp),
                        updated_at: activity.updated_at().0,
                    },
                );
                missing.remove(&sid);
                if missing.is_empty() {
                    break 'walk;
                }
            }
        }
        Ok(metadata)
    }

    fn cached_rollouts(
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
            let metadata = match ExternalFsIo::symlink_metadata(&directory) {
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
            let entries = match ExternalFsIo::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            for entry in entries {
                let entry = entry.map_err(|error| error.to_string())?;
                entries_seen += 1;
                if entries_seen > Self::MAX_SESSION_ENTRIES {
                    break 'walk;
                }
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if !kind.is_file() || kind.is_symlink() {
                    continue;
                }
                files += 1;
                if files > Self::MAX_SESSION_FILES {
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
