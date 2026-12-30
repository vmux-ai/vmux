use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(test)]
use vmux_contract::session::history::Received;
use vmux_contract::session::history::{Boundary, FileFacts};
use vmux_contract::session::{ArchiveState, ProviderSession};
use vmux_path::ReadOnlyFile;

use super::CodexLine;
use super::archive::{ArchiveFailure, CodexArchiveReadJob, CodexArchiveWriteJob};
use super::rollout::{RolloutLocator, RolloutScanner, SessionIndex};
use crate::host::external::conversation::{FileConversation, ReadResult};

pub(crate) struct Reader {
    root: PathBuf,
    index: PathBuf,
    sessions: PathBuf,
    hints: HashMap<String, i64>,
}

impl From<(&Path, Vec<(String, i64)>)> for Reader {
    fn from((root, hints): (&Path, Vec<(String, i64)>)) -> Self {
        let mut reader = Self::at(root);
        for (id, created_at) in hints {
            reader.hints.insert(id, created_at);
        }
        reader
    }
}

impl TryFrom<&Reader> for Option<HashMap<String, ArchiveState>> {
    type Error = String;

    fn try_from(reader: &Reader) -> Result<Self, Self::Error> {
        Self::try_from(CodexArchiveReadJob(reader.root.clone()))
    }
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

    pub(crate) fn set_archive(
        &self,
        sid: &str,
        archived: bool,
    ) -> Result<ArchiveState, ArchiveFailure> {
        ArchiveState::try_from(CodexArchiveWriteJob {
            root: self.root.clone(),
            sid: sid.to_string(),
            archived,
        })
    }

    pub(crate) fn locate_rollout(
        &self,
        sid: &str,
        created_at: i64,
        open_file: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<Option<PathBuf>, String> {
        Option::<PathBuf>::try_from(RolloutLocator {
            sessions: &self.sessions,
            sid,
            created_at,
            open_file,
        })
    }

    pub(crate) fn conversation_open(
        path: &Path,
        file: File,
        metadata: Metadata,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
    ) -> Result<ReadResult, String> {
        FileConversation::new(path).read_open(file, metadata, cursor, known, tail_bytes, |line| {
            Vec::from(CodexLine(line))
        })
    }

    pub(crate) fn before_open(
        path: &Path,
        file: File,
        metadata: Metadata,
        boundary: Boundary,
        known: Option<&FileFacts>,
    ) -> Result<ReadResult, String> {
        FileConversation::new(path).before_open(file, metadata, boundary, known, |line| {
            Vec::from(CodexLine(line))
        })
    }

    #[cfg(test)]
    pub(crate) fn conversation(
        &self,
        sid: &str,
        created_at: i64,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
    ) -> Result<ReadResult, String> {
        let Some(path) = self.locate_rollout(sid, created_at, |path| {
            ReadOnlyFile::try_from(path).map(|file| file.0)
        })?
        else {
            return Ok(ReadResult {
                path: None,
                history: Received::messages(Vec::new(), cursor.is_none()),
                watch_paths: Vec::new(),
                cursor: cursor.unwrap_or_default(),
                complete: true,
            });
        };
        Self::conversation_file(&path, cursor, known, FileConversation::TAIL_BYTES)
    }

    #[cfg(test)]
    pub(crate) fn conversation_file(
        path: &Path,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
    ) -> Result<ReadResult, String> {
        FileConversation::new(path)
            .read(cursor, known, tail_bytes, |line| Vec::from(CodexLine(line)))
    }

    #[cfg(test)]
    pub(crate) fn before(
        path: &Path,
        boundary: Boundary,
        known: Option<&FileFacts>,
    ) -> Result<ReadResult, String> {
        FileConversation::new(path).before(boundary, known, |line| Vec::from(CodexLine(line)))
    }
}

impl TryFrom<&Reader> for Vec<ProviderSession> {
    type Error = String;

    fn try_from(reader: &Reader) -> Result<Self, Self::Error> {
        let indexed = match ReadOnlyFile::try_from(reader.index.as_path()) {
            Ok(ReadOnlyFile(file)) => HashMap::from(SessionIndex(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => return Err(error.to_string()),
        };
        let metadata = HashMap::try_from(RolloutScanner {
            sessions: &reader.sessions,
            hints: &reader.hints,
            indexed: &indexed,
            open_file: |path: &Path| ReadOnlyFile::try_from(path).map(|file| file.0),
        })?;
        let archives = Option::<HashMap<String, ArchiveState>>::try_from(reader)
            .ok()
            .flatten();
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
