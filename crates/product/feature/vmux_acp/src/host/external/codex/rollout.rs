use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vmux_ecs::time::{CivilDate, CivilDateTime, EpochMillis, Utc};

use super::RolloutActivity;
use crate::host::external::{BoundedLines, PromptText, Timestamp};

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

pub(in crate::host::external) struct RolloutLocator<'a, F> {
    pub sessions: &'a Path,
    pub sid: &'a str,
    pub created_at: i64,
    pub open_file: F,
}

impl<F: Fn(&Path) -> io::Result<File>> TryFrom<RolloutLocator<'_, F>> for Option<PathBuf> {
    type Error = String;

    fn try_from(locator: RolloutLocator<'_, F>) -> Result<Self, Self::Error> {
        let Ok(created_at) = CivilDateTime::try_from(Utc(EpochMillis(locator.created_at))) else {
            return Ok(None);
        };
        let base_date = CivilDate::from(created_at);
        let suffix = format!("-{}.jsonl", locator.sid);
        for offset in [-1, 0, 1] {
            let Some(date) = base_date + offset else {
                continue;
            };
            let directory = locator
                .sessions
                .join(format!("{:04}", date.year))
                .join(format!("{:02}", date.month))
                .join(format!("{:02}", date.day));
            let metadata = match directory.symlink_metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            let entries = directory.read_dir().map_err(|error| error.to_string())?;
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
                let file = (locator.open_file)(&path).map_err(|error| error.to_string())?;
                let Some(line) = BoundedLines::from(BufReader::new(file)).next() else {
                    continue;
                };
                let Ok(meta) = serde_json::from_str::<CodexMetaLine>(&line) else {
                    continue;
                };
                if meta.payload.session_id == locator.sid {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }
}

struct CachedRollouts<'a> {
    sessions: &'a Path,
    hints: &'a HashMap<String, i64>,
    indexed: &'a HashMap<String, CodexIndexed>,
}

impl TryFrom<CachedRollouts<'_>> for HashMap<String, i64> {
    type Error = String;

    fn try_from(rollouts: CachedRollouts<'_>) -> Result<Self, Self::Error> {
        let mut directories = HashMap::<PathBuf, HashSet<String>>::new();
        let mut unresolved = HashSet::new();
        for id in rollouts.indexed.keys() {
            let Some(created_at) = rollouts.hints.get(id) else {
                continue;
            };
            let Ok(created_at) = CivilDateTime::try_from(Utc(EpochMillis(*created_at))) else {
                continue;
            };
            let base_date = CivilDate::from(created_at);
            unresolved.insert(id.clone());
            for offset in [-1, 0, 1] {
                let Some(date) = base_date + offset else {
                    continue;
                };
                let directory = rollouts
                    .sessions
                    .join(format!("{:04}", date.year))
                    .join(format!("{:02}", date.month))
                    .join(format!("{:02}", date.day));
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
            let metadata = match directory.symlink_metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            if !metadata.file_type().is_dir() {
                continue;
            }
            let entries = match directory.read_dir() {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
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
                let Ok(activity) = RolloutActivity::try_from(path.as_path()) else {
                    continue;
                };
                if expected.contains(&activity.sid) {
                    let id = activity.sid;
                    if unresolved.remove(&id) {
                        found.insert(id, activity.updated_at.0);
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

pub(super) struct SessionIndex(pub(super) File);

impl From<SessionIndex> for HashMap<String, CodexIndexed> {
    fn from(index: SessionIndex) -> Self {
        let mut indexed = HashMap::<String, CodexIndexed>::new();
        for line in BoundedLines::from(BufReader::new(index.0)) {
            let Ok(entry) = serde_json::from_str::<CodexIndexLine>(&line) else {
                continue;
            };
            if entry.id.trim().is_empty() {
                continue;
            }
            let updated_at = i64::from(Timestamp(&entry.updated_at));
            let candidate = CodexIndexed {
                title: String::from(PromptText(&entry.thread_name)),
                updated_at,
            };
            match indexed.get(&entry.id) {
                Some(current) if current.updated_at > candidate.updated_at => {}
                _ => {
                    indexed.insert(entry.id, candidate);
                }
            }
        }
        indexed
    }
}

pub(super) struct RolloutScanner<'a, F> {
    pub sessions: &'a Path,
    pub hints: &'a HashMap<String, i64>,
    pub indexed: &'a HashMap<String, CodexIndexed>,
    pub open_file: F,
}

impl<F: Fn(&Path) -> io::Result<File>> TryFrom<RolloutScanner<'_, F>>
    for HashMap<String, CodexMeta>
{
    type Error = String;

    fn try_from(scanner: RolloutScanner<'_, F>) -> Result<Self, Self::Error> {
        let mut metadata = HashMap::new();
        let mut missing = scanner.indexed.keys().cloned().collect::<HashSet<_>>();
        let cached_rollouts = HashMap::<String, i64>::try_from(CachedRollouts {
            sessions: scanner.sessions,
            hints: scanner.hints,
            indexed: scanner.indexed,
        })?;
        for id in scanner.indexed.keys() {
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
        let Ok(root) = scanner.sessions.canonicalize() else {
            return Ok(metadata);
        };
        let mut directories = vec![(root, 0usize)];
        let mut entries_seen = 0usize;
        let mut files = 0usize;
        'walk: while let Some((directory, depth)) = directories.pop() {
            let Ok(entries) = directory.read_dir() else {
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
                let Some((sid, meta)) = Option::from(RolloutMetaReader {
                    path: &path,
                    missing: &missing,
                    open_file: &scanner.open_file,
                }) else {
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

struct RolloutMetaReader<'a, F> {
    path: &'a Path,
    missing: &'a HashSet<String>,
    open_file: &'a F,
}

impl<F: Fn(&Path) -> io::Result<File>> From<RolloutMetaReader<'_, F>>
    for Option<(String, CodexMeta)>
{
    fn from(reader: RolloutMetaReader<'_, F>) -> Self {
        let activity = RolloutActivity::try_from(reader.path).ok()?;
        if !reader.missing.contains(&activity.sid) {
            return None;
        }
        let file = (reader.open_file)(reader.path).ok()?;
        let line = BoundedLines::from(BufReader::new(file)).next()?;
        let envelope = serde_json::from_str::<CodexMetaLine>(&line).ok()?;
        if envelope.payload.session_id != activity.sid || envelope.payload.cwd.trim().is_empty() {
            return None;
        }
        Some((
            activity.sid,
            CodexMeta {
                cwd: envelope.payload.cwd,
                created_at: i64::from(Timestamp(&envelope.payload.timestamp)),
                updated_at: activity.updated_at.0,
            },
        ))
    }
}
