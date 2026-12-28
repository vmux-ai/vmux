use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use vmux_contract::session::{ProviderSession, history::Received};
use vmux_path::{DirectoryEntries, ReadOnlyFile};

use super::{BoundedLines, PromptText, Timestamp};

pub(super) struct Reader {
    sessions: PathBuf,
}

impl Reader {
    const MAX_SESSIONS: usize = 50_000;

    pub(super) fn conversation(
        root: &Path,
        sid: &str,
        readers: &super::NativeReaders,
        spawn: impl FnOnce(&Path, &[&str]) -> std::io::Result<std::process::Child>,
    ) -> Result<super::conversation::ReadResult, String> {
        if !super::conversation::SessionFileId(sid).is_valid() {
            return Err("invalid session history identifier".into());
        }
        let home = vmux_path::UserHome::current().ok_or("local history reader is unavailable")?;
        let python = home
            .as_path()
            .join(".local/share/uv/tools/mistral-vibe/bin/python3");
        let mut process = readers.0.lock().map_err(|error| error.to_string())?;
        if process.is_none() {
            let child =
                spawn(&python, &["-B", "-u", "-c", READER]).map_err(|error| error.to_string())?;
            *process = Some(super::conversation::ProcessReader::new(child)?);
        }
        let reader = process.as_mut().unwrap();
        let request = serde_json::json!({"root": root, "id": sid});
        let result = serde_json::to_writer(&mut reader.input, &request)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                reader
                    .input
                    .write_all(b"\n")
                    .map_err(|error| error.to_string())
            })
            .and_then(|()| reader.input.flush().map_err(|error| error.to_string()))
            .and_then(|()| {
                reader
                    .output
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|error| error.to_string())?
            })
            .and_then(|value| {
                if let Some(error) = value.get("error").and_then(serde_json::Value::as_str) {
                    Err(error.into())
                } else {
                    Ok(value)
                }
            });
        if result.is_err() {
            process.take();
        }
        let value = result?;
        let watch_paths = value
            .get("files")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(PathBuf::from))
            .collect::<Vec<_>>();
        let history = Received::from(super::conversation::ChatJson(
            value.get("history").unwrap_or(&serde_json::Value::Null),
        ));
        Ok(super::conversation::ReadResult {
            path: watch_paths.first().cloned(),
            watch_paths,
            history,
            cursor: value
                .get("cursor")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default(),
            complete: true,
        })
    }

    pub(super) fn at(root: &Path) -> Self {
        Self {
            sessions: root.join("logs/session"),
        }
    }
}

const READER: &str = r#"
import json, sys
from pathlib import Path
from mistralai_vibe_local_harness.vibe._storage import UnifiedSessionStore
stores = {}
for line in sys.stdin:
    try:
        request = json.loads(line)
        root, session_id = request['root'], request['id']
        if not session_id or Path(session_id).name != session_id or session_id in ('.', '..'):
            raise ValueError('invalid session identifier')
        key = (root, session_id)
        if key not in stores: stores[key] = UnifiedSessionStore(Path(root), session_id)
        store = stores[key]
        stored = store.load()
        response = {'history': stored.projection_state.snapshot.history.entries[-500:],
                    'cursor': stored.projection_state.watermark,
                    'files': [str(store.session_root / 'CURRENT'), str(store.session_root / stored.manifest.recovery_journal_segment.path)]}
    except Exception as error:
        response = {'error': str(error)}
    print(json.dumps(response), flush=True)
"#;

impl TryFrom<&Reader> for Vec<ProviderSession> {
    type Error = String;

    fn try_from(reader: &Reader) -> Result<Self, Self::Error> {
        let root = match reader.sessions.canonicalize() {
            Ok(root) => root,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let entries = match DirectoryEntries::try_from(root.as_path()) {
            Ok(DirectoryEntries(entries)) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut sessions = Vec::new();
        for (index, entry) in entries.flatten().enumerate() {
            if index >= Reader::MAX_SESSIONS {
                break;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() || kind.is_symlink() {
                continue;
            }
            let path = entry.path().join("meta.json");
            if path
                .symlink_metadata()
                .ok()
                .is_none_or(|meta| meta.file_type().is_symlink())
            {
                continue;
            }
            let Ok(ReadOnlyFile(file)) = ReadOnlyFile::try_from(path.as_path()) else {
                continue;
            };
            let Some(meta) = VibeMeta::read_file(file, &path) else {
                continue;
            };
            let title = PromptText(&meta.title).compact();
            sessions.push(ProviderSession {
                kind: "acp:mistral-vibe".to_string(),
                sid: meta.session_id,
                agent: "mistral-vibe".to_string(),
                agent_name: "Mistral Vibe".to_string(),
                name: title.clone(),
                cwd: meta.cwd,
                created_at: meta.created_at,
                updated_at: meta.updated_at,
                conversation_title: title.clone(),
                last_prompt: title,
                ..Default::default()
            });
        }
        Ok(sessions)
    }
}

#[derive(Default)]
struct VibeMeta {
    session_id: String,
    title: String,
    cwd: String,
    created_at: i64,
    updated_at: i64,
}

impl VibeMeta {
    fn read_file(file: File, path: &Path) -> Option<Self> {
        let mut meta = Self::default();
        for line in BoundedLines::new(BufReader::new(file)).take(160) {
            let line = line.trim();
            if line.starts_with("\"tools_available\"") {
                break;
            }
            meta.read(line);
        }
        if meta.session_id.is_empty() || meta.cwd.is_empty() {
            return None;
        }
        if meta.updated_at == 0 {
            meta.updated_at = FileTime(path).modified();
        }
        Some(meta)
    }

    fn read(&mut self, line: &str) {
        let line = JsonLine(line);
        if let Some(value) = line.string("session_id") {
            self.session_id = value;
        } else if let Some(value) = line.string("title") {
            self.title = value;
        } else if let Some(value) = line.string("working_directory") {
            self.cwd = value;
        } else if let Some(value) = line.string("start_time") {
            self.created_at = Timestamp(&value).parse();
        } else if let Some(value) = line.string("end_time") {
            self.updated_at = Timestamp(&value).parse();
        }
    }
}

struct JsonLine<'a>(&'a str);

impl JsonLine<'_> {
    fn string(&self, name: &str) -> Option<String> {
        let prefix = format!("\"{name}\":");
        let value = self.0.strip_prefix(&prefix)?.trim().trim_end_matches(',');
        serde_json::from_str(value).ok()
    }
}

struct FileTime<'a>(&'a Path);

impl FileTime<'_> {
    fn modified(&self) -> i64 {
        let Ok(modified) = self.0.metadata().and_then(|metadata| metadata.modified()) else {
            return 0;
        };
        let Ok(duration) = modified.duration_since(UNIX_EPOCH) else {
            return 0;
        };
        duration.as_millis().min(i64::MAX as u128) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        root: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                root: tempfile::tempdir().unwrap(),
            }
        }

        fn path(&self) -> &Path {
            self.root.path()
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    #[test]
    fn vibe_reader_reads_metadata_without_the_large_tool_manifest() {
        let fixture = Fixture::new();
        fixture.write(
            "logs/session/session_1/meta.json",
            r#"{
  "session_id": "vibe-1",
  "start_time": "2026-10-18T16:00:00Z",
  "end_time": "2026-10-18T16:05:00Z",
  "environment": {
    "working_directory": "/work/vmux"
  },
  "title": "Build the session catalog",
  "stats": {
    "steps": 1
  },
  "tools_available": []
}
"#,
        );

        let sessions = Vec::<ProviderSession>::try_from(&Reader::at(fixture.path())).unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].sid, "vibe-1");
        assert_eq!(sessions[0].cwd, "/work/vmux");
        assert_eq!(sessions[0].name, "Build the session catalog");
    }
}
