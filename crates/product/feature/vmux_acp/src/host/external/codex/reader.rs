use std::collections::HashMap;
use std::path::{Path, PathBuf};

use vmux_session::{ArchiveState, ProviderSession};

use super::CodexConversationDecoder;
use super::archive::{ArchiveFailure, CodexArchive};
use super::rollout::{RolloutLocator, RolloutScanner, SessionIndex};
use crate::host::external::Reader as ProviderReader;
use crate::host::external::conversation::{FileConversation, ReadResult};

pub(crate) struct Reader {
    root: PathBuf,
    index: PathBuf,
    sessions: PathBuf,
    hints: HashMap<String, i64>,
}

impl Reader {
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

    pub(crate) fn archives(&self) -> Result<Option<HashMap<String, ArchiveState>>, String> {
        CodexArchive(&self.root).archives()
    }

    pub(crate) fn set_archive(
        &self,
        sid: &str,
        archived: bool,
    ) -> Result<ArchiveState, ArchiveFailure> {
        CodexArchive(&self.root).set_archive(sid, archived)
    }

    pub(crate) fn conversation(
        &self,
        sid: &str,
        created_at: i64,
        cursor: Option<u64>,
        known: Option<&vmux_session::history::FileFacts>,
    ) -> Result<ReadResult, String> {
        let locator = RolloutLocator {
            sessions: &self.sessions,
        };
        let Some(path) = locator.locate(sid, created_at)? else {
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
        FileConversation::new(path).read(cursor, known, tail_bytes, CodexConversationDecoder)
    }

    pub(crate) fn before(
        path: &Path,
        boundary: vmux_session::history::Boundary,
        known: Option<&vmux_session::history::FileFacts>,
    ) -> Result<ReadResult, String> {
        FileConversation::new(path).before(boundary, known, CodexConversationDecoder)
    }
}

impl ProviderReader for Reader {
    fn read(&self) -> Result<Vec<ProviderSession>, String> {
        let indexed = SessionIndex(&self.index).read()?;
        let scanner = RolloutScanner {
            sessions: &self.sessions,
            hints: &self.hints,
        };
        let metadata = scanner.metadata(&indexed)?;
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
