use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vmux_session::ProviderSession;

use crate::driver::conversation::{FileConversation, ReadResult};
use crate::host::external::Reader as ProviderReader;
use crate::host::external::codex::CodexConversationDecoder;

mod archive;
mod rollout;

pub(crate) struct Reader {
    root: PathBuf,
    index: PathBuf,
    sessions: PathBuf,
    hints: HashMap<String, i64>,
}

#[derive(Debug)]
pub(crate) struct ArchiveFailure {
    pub message: String,
    pub retryable: bool,
}

impl ArchiveFailure {
    fn fatal(message: String) -> Self {
        Self {
            message,
            retryable: false,
        }
    }

    fn sqlite(error: rusqlite::Error) -> Self {
        let retryable = matches!(&error, rusqlite::Error::SqliteFailure(code, _) if matches!(code.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked));
        Self {
            message: error.to_string(),
            retryable,
        }
    }
}

impl Reader {
    const MAX_SESSION_DEPTH: usize = 8;
    const MAX_SESSION_ENTRIES: usize = 100_000;
    const MAX_SESSION_FILES: usize = 50_000;

    pub(crate) fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            index: root.join("session_index.jsonl"),
            sessions: root.join("sessions"),
            hints: HashMap::new(),
        }
    }

    pub(crate) fn with_hints(mut self, hints: Vec<(String, i64)>) -> Self {
        for (id, created_at) in hints {
            self.hints.insert(id, created_at);
        }
        self
    }

    pub(crate) fn conversation(
        &self,
        sid: &str,
        created_at: i64,
        cursor: Option<u64>,
        known: Option<&vmux_session::history::FileFacts>,
    ) -> Result<ReadResult, String> {
        let Some(path) = self.rollout(sid, created_at)? else {
            return Ok(ReadResult {
                path: None,
                history: vmux_session::history::Received::messages(Vec::new(), cursor.is_none()),
                watch_paths: Vec::new(),
                cursor: cursor.unwrap_or_default(),
                complete: true,
            });
        };
        Self::conversation_file(&path, cursor, known, FileConversation::TAIL_BYTES)
    }

    pub(crate) fn conversation_file(
        path: &Path,
        cursor: Option<u64>,
        known: Option<&vmux_session::history::FileFacts>,
        tail_bytes: u64,
    ) -> Result<ReadResult, String> {
        FileConversation::read(path, cursor, known, tail_bytes, CodexConversationDecoder)
    }

    pub(crate) fn before(
        path: &Path,
        boundary: vmux_session::history::Boundary,
        known: Option<&vmux_session::history::FileFacts>,
    ) -> Result<ReadResult, String> {
        FileConversation::before(path, boundary, known, CodexConversationDecoder)
    }
}

impl ProviderReader for Reader {
    fn read(&self) -> Result<Vec<ProviderSession>, String> {
        let indexed = self.indexed()?;
        let metadata = self.metadata(&indexed)?;
        let archives = self.archives().ok().flatten();
        let mut sessions = Vec::new();
        for (id, indexed) in indexed {
            let Some(metadata) = metadata.get(&id) else {
                continue;
            };
            let archive = archives
                .as_ref()
                .and_then(|archives| archives.get(&id).copied());
            sessions.push(ProviderSession {
                kind: "acp:codex".to_string(),
                sid: id,
                agent: "codex".to_string(),
                agent_name: "Codex".to_string(),
                name: indexed.title.clone(),
                cwd: metadata.cwd.clone(),
                created_at: metadata.created_at,
                updated_at: indexed.updated_at.max(metadata.updated_at),
                conversation_title: indexed.title.clone(),
                last_prompt: indexed.title,
                archive,
                ..Default::default()
            });
        }
        Ok(sessions)
    }
}

#[derive(Deserialize)]
struct CodexIndexLine {
    id: String,
    thread_name: String,
    updated_at: String,
}

struct CodexIndexed {
    title: String,
    updated_at: i64,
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

struct CodexMeta {
    cwd: String,
    created_at: i64,
    updated_at: i64,
}
