use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use vmux_api::session::{AgentAttachment, AssistantBlock, Message};
use vmux_session::{ArchiveState, ProviderSession, SourceUpdatedAt};

use super::{
    BoundedLines, PromptText, Reader as ProviderReader, Timestamp,
    conversation::{Decoder as ConversationDecoder, FileConversation, JsonText, ReadResult},
};

pub(super) struct Reader {
    root: PathBuf,
    index: PathBuf,
    sessions: PathBuf,
    hints: HashMap<String, i64>,
}

#[derive(Debug)]
pub(super) struct ArchiveFailure {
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
    pub(super) fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            index: root.join("session_index.jsonl"),
            sessions: root.join("sessions"),
            hints: HashMap::new(),
        }
    }

    pub(super) fn with_hints(mut self, hints: Vec<(String, i64)>) -> Self {
        for (id, created_at) in hints {
            self.hints.insert(id, created_at);
        }
        self
    }

    pub(super) fn conversation(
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

    pub(super) fn conversation_file(
        path: &Path,
        cursor: Option<u64>,
        known: Option<&vmux_session::history::FileFacts>,
        tail_bytes: u64,
    ) -> Result<ReadResult, String> {
        FileConversation::read(path, cursor, known, tail_bytes, CodexConversationDecoder)
    }

    pub(super) fn before(
        path: &Path,
        boundary: vmux_session::history::Boundary,
        known: Option<&vmux_session::history::FileFacts>,
    ) -> Result<ReadResult, String> {
        FileConversation::before(path, boundary, known, CodexConversationDecoder)
    }

    pub(super) fn archives(&self) -> Result<Option<HashMap<String, ArchiveState>>, String> {
        let Some(path) = self.state_database()? else {
            return Ok(None);
        };
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|error| error.to_string())?;
        connection
            .busy_timeout(std::time::Duration::from_millis(100))
            .map_err(|error| error.to_string())?;
        let mut statement =
            match connection.prepare("SELECT id, archived, archived_at, updated_at FROM threads") {
                Ok(statement) => statement,
                Err(_) => return Ok(None),
            };
        let rows = statement
            .query_map([], |row| {
                let id = row.get::<_, String>(0)?;
                let archived = row.get::<_, bool>(1)?;
                let archived_at = row.get::<_, Option<i64>>(2)?;
                let updated_at = row.get::<_, i64>(3)?;
                Ok((id, archived, archived_at, updated_at))
            })
            .map_err(|error| error.to_string())?;
        let mut archives = HashMap::new();
        for row in rows {
            let (id, archived, archived_at, updated_at) = row.map_err(|error| error.to_string())?;
            let state = if archived {
                ArchiveState::Archived(Self::milliseconds(archived_at.unwrap_or(updated_at)))
            } else {
                ArchiveState::Active(Self::milliseconds(updated_at))
            };
            archives.insert(id, state);
        }
        Ok(Some(archives))
    }

    pub(super) fn set_archive(
        &self,
        sid: &str,
        archived: bool,
    ) -> Result<ArchiveState, ArchiveFailure> {
        let Some(path) = self.state_database().map_err(ArchiveFailure::fatal)? else {
            return Err(ArchiveFailure::fatal(
                "Codex state database is unavailable".to_string(),
            ));
        };
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(ArchiveFailure::sqlite)?;
        connection
            .busy_timeout(std::time::Duration::from_millis(500))
            .map_err(ArchiveFailure::sqlite)?;
        let now = Utc::now().timestamp();
        let archived_at = archived.then_some(now);
        let changed = connection
            .execute(
                "UPDATE threads SET archived = ?1, archived_at = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![archived, archived_at, now, sid],
            )
            .map_err(ArchiveFailure::sqlite)?;
        if changed != 1 {
            return Err(ArchiveFailure::fatal(format!(
                "Codex session not found: {sid}"
            )));
        }
        let now = Self::milliseconds(now);
        Ok(if archived {
            ArchiveState::Archived(now)
        } else {
            ArchiveState::Active(now)
        })
    }

    fn state_database(&self) -> Result<Option<PathBuf>, String> {
        let entries = match crate::driver::fs::ExternalFsIo::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let mut selected = None::<(u32, PathBuf)>;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if !kind.is_file() || kind.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(version) = name
                .strip_prefix("state_")
                .and_then(|name| name.strip_suffix(".sqlite"))
                .and_then(|version| version.parse::<u32>().ok())
            else {
                continue;
            };
            if selected
                .as_ref()
                .is_none_or(|(current, _)| version > *current)
            {
                selected = Some((version, entry.path()));
            }
        }
        let Some((_, path)) = selected else {
            return Ok(None);
        };
        let root = self
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        if path.parent() != Some(root.as_path()) {
            return Err("Codex state database escaped its root".to_string());
        }
        Ok(Some(path))
    }

    fn milliseconds(value: i64) -> i64 {
        if value == 0 || value.abs() >= 10_000_000_000 {
            value
        } else {
            value.saturating_mul(1_000)
        }
    }

    fn rollout(&self, sid: &str, created_at: i64) -> Result<Option<PathBuf>, String> {
        let Some(created_at) = chrono::DateTime::<Utc>::from_timestamp_millis(created_at) else {
            return Ok(None);
        };
        let suffix = format!("-{sid}.jsonl");
        for offset in [-1, 0, 1] {
            let date = created_at.date_naive() + Duration::days(offset);
            let directory = self
                .sessions
                .join(format!("{:04}", date.year()))
                .join(format!("{:02}", date.month()))
                .join(format!("{:02}", date.day()));
            let metadata = match crate::driver::fs::ExternalFsIo::symlink_metadata(&directory) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.file_type().is_symlink() {
                return Err("Codex rollout directory is a symlink".to_string());
            }
            let entries = crate::driver::fs::ExternalFsIo::read_dir(&directory)
                .map_err(|error| error.to_string())?;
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
                let file = crate::driver::fs::ExternalFsIo::open(&path)
                    .map_err(|error| error.to_string())?;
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

    fn indexed(&self) -> Result<HashMap<String, CodexIndexed>, String> {
        let file = match crate::driver::fs::ExternalFsIo::open(&self.index) {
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

    fn metadata(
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
            let Ok(entries) = crate::driver::fs::ExternalFsIo::read_dir(&directory) else {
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
                if !missing.contains(&activity.sid) {
                    continue;
                }
                let Ok(file) = crate::driver::fs::ExternalFsIo::open(&path) else {
                    continue;
                };
                let Some(line) = BoundedLines::new(BufReader::new(file)).next() else {
                    continue;
                };
                let Ok(envelope) = serde_json::from_str::<CodexMetaLine>(&line) else {
                    continue;
                };
                if envelope.payload.session_id != activity.sid
                    || envelope.payload.cwd.trim().is_empty()
                {
                    continue;
                }
                metadata.insert(
                    activity.sid.clone(),
                    CodexMeta {
                        cwd: envelope.payload.cwd,
                        created_at: Timestamp::parse(&envelope.payload.timestamp),
                        updated_at: activity.updated_at,
                    },
                );
                missing.remove(&activity.sid);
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
                let date = created_at.date_naive() + Duration::days(offset);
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
            let metadata = match crate::driver::fs::ExternalFsIo::symlink_metadata(&directory) {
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
            let entries = match crate::driver::fs::ExternalFsIo::read_dir(&directory) {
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
                if expected.contains(&activity.sid) {
                    let id = activity.sid;
                    if unresolved.remove(&id) {
                        found.insert(id, activity.updated_at);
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

pub(super) struct RolloutActivity {
    sid: String,
    updated_at: i64,
}

impl RolloutActivity {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let metadata = crate::driver::fs::ExternalFsIo::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        let start = stem.len().checked_sub(36)?;
        let sid = stem.get(start..)?.to_string();
        let updated_at = metadata
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Some(Self { sid, updated_at })
    }

    pub(super) fn sid(&self) -> &str {
        &self.sid
    }

    pub(super) fn updated_at(&self) -> SourceUpdatedAt {
        SourceUpdatedAt(self.updated_at)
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

#[derive(Deserialize)]
struct CodexConversationLine {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexConversationPayload,
}

struct CodexConversationDecoder;

impl ConversationDecoder for CodexConversationDecoder {
    fn messages(&mut self, line: &str) -> Vec<Message> {
        let Ok(decoded) = serde_json::from_str::<CodexConversationLine>(line) else {
            return Vec::new();
        };
        decoded
            .message(ConversationIdentity::of(line))
            .into_iter()
            .collect()
    }
}

struct ConversationIdentity;

impl ConversationIdentity {
    fn of(line: &str) -> String {
        let mut hasher = DefaultHasher::new();
        line.hash(&mut hasher);
        format!("codex-history-{:016x}", hasher.finish())
    }
}

impl CodexConversationLine {
    fn message(self, fallback_id: String) -> Option<Message> {
        if self.kind != "response_item" {
            return None;
        }
        match self.payload.kind.as_str() {
            "message" => self.payload.visible_message(),
            "custom_tool_call" => self.payload.tool_use(&self.payload.input),
            "function_call" => self.payload.tool_use(&self.payload.arguments),
            "custom_tool_call_output" | "function_call_output" => self.payload.tool_result(),
            "web_search_call" => self.payload.web_search(fallback_id),
            "reasoning" => self.payload.reasoning_message(),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct CodexConversationPayload {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Vec<CodexConversationContent>,
    #[serde(default)]
    summary: Vec<CodexConversationContent>,
    #[serde(default)]
    call_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    output: serde_json::Value,
    #[serde(default)]
    action: serde_json::Value,
    #[serde(default)]
    status: String,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    internal_chat_message_metadata_passthrough: Option<CodexMessageMetadata>,
}

impl CodexConversationPayload {
    fn visible_message(&self) -> Option<Message> {
        match self.role.as_str() {
            "user" => self.user_message(),
            "assistant" => self.assistant_message(),
            _ => None,
        }
    }

    fn user_message(&self) -> Option<Message> {
        if self
            .internal_chat_message_metadata_passthrough
            .as_ref()
            .is_some_and(CodexMessageMetadata::internal)
        {
            return None;
        }
        let mut parts = Vec::new();
        let mut attachments = Vec::new();
        let mut image = None;
        for content in &self.content {
            match content.kind.as_str() {
                "input_text" => {
                    if let Some(tag) = CodexImageTag::parse(&content.text) {
                        image = Some(tag);
                    } else if content.text.trim() != "</image>" && !content.text.trim().is_empty() {
                        parts.push(content.text.clone());
                    }
                }
                "input_image" => {
                    if let Some(tag) = image.take() {
                        attachments.push(tag.attachment());
                    }
                }
                _ => {}
            }
        }
        let text = parts.join("\n");
        if Self::internal_text(&text) || text.trim().is_empty() && attachments.is_empty() {
            return None;
        }
        Some(Message::user_with_attachments(text, attachments))
    }

    fn assistant_message(&self) -> Option<Message> {
        let parts = self
            .content
            .iter()
            .filter(|content| content.kind == "output_text" && !content.text.trim().is_empty())
            .map(|content| content.text.clone())
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::Text(parts.join("\n"))],
        })
    }

    fn tool_use(&self, args: &str) -> Option<Message> {
        let call_id = self.call_identity()?;
        if self.name.trim().is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::ToolUse {
                call_id,
                name: self.name.clone(),
                args: args.to_string(),
                parent_call_id: None,

                kind: None,
            }],
        })
    }

    fn tool_result(&self) -> Option<Message> {
        let call_id = self.call_identity()?;
        Some(Message::ToolResult {
            call_id,
            content: JsonText::new(&self.output).text(),
            is_error: self.is_error || self.status == "failed",
        })
    }

    fn web_search(&self, fallback_id: String) -> Option<Message> {
        let call_id = self.call_identity().unwrap_or(fallback_id);
        let args = if self.action.is_null() {
            String::new()
        } else {
            serde_json::to_string(&self.action).ok()?
        };
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::ToolUse {
                call_id,
                name: "web_search".to_string(),
                args,
                parent_call_id: None,

                kind: None,
            }],
        })
    }

    fn reasoning_message(&self) -> Option<Message> {
        let text = self
            .summary
            .iter()
            .filter(|content| content.kind == "summary_text" && !content.text.trim().is_empty())
            .map(|content| content.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::Thinking(text)],
        })
    }

    fn call_identity(&self) -> Option<String> {
        if !self.call_id.trim().is_empty() {
            return Some(self.call_id.clone());
        }
        if !self.id.trim().is_empty() {
            return Some(self.id.clone());
        }
        None
    }

    fn internal_text(text: &str) -> bool {
        let text = text.trim_start();
        text.starts_with("<codex_internal_context") || text.starts_with("<subagent_notification>")
    }
}

#[derive(Deserialize)]
struct CodexConversationContent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
}

#[derive(Default, Deserialize)]
struct CodexMessageMetadata {
    #[serde(default)]
    content_item_kinds: Vec<String>,
}

impl CodexMessageMetadata {
    fn internal(&self) -> bool {
        !self.content_item_kinds.is_empty()
            && !self
                .content_item_kinds
                .iter()
                .any(|kind| kind.starts_with("user."))
    }
}

struct CodexImageTag(PathBuf);

impl CodexImageTag {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if !text.starts_with("<image ") || !text.ends_with('>') {
            return None;
        }
        let (_, path) = text.split_once("path=\"")?;
        let (path, _) = path.split_once('"')?;
        if path.is_empty() {
            return None;
        }
        Some(Self(PathBuf::from(path)))
    }

    fn attachment(self) -> AgentAttachment {
        let name = self
            .0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("image")
            .to_string();
        let mime_type = match self
            .0
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("tif" | "tiff") => "image/tiff",
            Some("heic") => "image/heic",
            _ => "application/octet-stream",
        }
        .to_string();
        let size = crate::driver::fs::ExternalFsIo::metadata(&self.0)
            .map(|metadata| metadata.len())
            .unwrap_or_default();
        AgentAttachment {
            path: self.0.to_string_lossy().into_owned(),
            name,
            mime_type,
            size,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[test]
    fn bounded_initial_tail_backfills_every_message_through_the_first_prompt() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.jsonl");
        let mut body = String::new();
        let mut expected = Vec::new();
        for index in 0..1230 {
            let (role, text) = if index == 0 {
                ("user", "First request".to_string())
            } else {
                ("assistant", format!("Answer {index}"))
            };
            let content_kind = if role == "user" {
                "input_text"
            } else {
                "output_text"
            };
            body.push_str(&serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":role, "content":[{"type":content_kind, "text":text}]}}).to_string());
            body.push('\n');
            expected.push(if index == 0 {
                Message::user(text)
            } else {
                Message::Assistant {
                    blocks: vec![vmux_api::session::AssistantBlock::Text(text)],
                }
            });
        }
        std::fs::write(&path, body).unwrap();
        let tail =
            Reader::conversation_file(&path, None, None, FileConversation::TAIL_BYTES).unwrap();
        assert_eq!(tail.history.entries.len(), 512);
        let mut actual = tail.messages();
        let mut before = tail.history.file.as_ref().and_then(|file| file.before);
        let mut pages = 0;
        while let Some(boundary) = before {
            let page = Reader::before(&path, boundary, None).unwrap();
            assert!(
                page.history
                    .file
                    .as_ref()
                    .and_then(|file| file.before)
                    .is_none_or(|next| next < boundary)
            );
            let mut prefix = page
                .history
                .entries
                .into_iter()
                .map(|(_, message)| message)
                .collect::<Vec<_>>();
            prefix.append(&mut actual);
            actual = prefix;
            before = page.history.file.as_ref().and_then(|file| file.before);
            pages += 1;
        }
        assert_eq!(pages, 2);
        assert_eq!(actual, expected);
    }

    #[test]
    fn oversized_middle_record_does_not_hide_an_older_prompt() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.jsonl");
        let mut body = serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":"user", "content":[{"type":"input_text", "text":"First request"}]}}).to_string();
        body.push('\n');
        body.push_str(&"x".repeat((FileConversation::TAIL_BYTES + 1024) as usize));
        body.push('\n');
        body.push_str(&serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":"assistant", "content":[{"type":"output_text", "text":"Latest answer"}]}}).to_string());
        body.push('\n');
        std::fs::write(&path, body).unwrap();
        let tail =
            Reader::conversation_file(&path, None, None, FileConversation::TAIL_BYTES).unwrap();
        let mut before = tail.history.file.as_ref().and_then(|file| file.before);
        let mut found = Vec::new();
        while let Some(boundary) = before {
            let page = Reader::before(&path, boundary, None).unwrap();
            assert!(
                page.history
                    .file
                    .as_ref()
                    .and_then(|file| file.before)
                    .is_none_or(|next| next < boundary)
            );
            found.extend(page.history.entries.into_iter().map(|(_, message)| message));
            before = page.history.file.as_ref().and_then(|file| file.before);
        }
        assert_eq!(found, vec![Message::user("First request")]);
    }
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

        fn archive(&self, id: &str, archived: bool, archived_at: Option<i64>, updated_at: i64) {
            let connection = Connection::open(self.path().join("state_5.sqlite")).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS threads (id TEXT PRIMARY KEY, archived INTEGER NOT NULL, archived_at INTEGER, updated_at INTEGER NOT NULL)",
                )
                .unwrap();
            connection
                .execute(
                    "INSERT OR REPLACE INTO threads (id, archived, archived_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![id, archived, archived_at, updated_at],
                )
                .unwrap();
        }
    }

    #[test]
    fn accepted_file_identity_preserves_append_cursor_and_restarts_replacement_reads() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("history.jsonl");
        let original = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"original"}]}}
"#;
        std::fs::write(&path, original).unwrap();
        let initial = Reader::conversation_file(&path, None, None, 4096).unwrap();
        let known = initial.history.file.as_ref().unwrap();
        let appended = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"appended"}]}}
"#;
        std::fs::write(&path, format!("{original}{appended}")).unwrap();
        let updated =
            Reader::conversation_file(&path, Some(initial.cursor), Some(known), 4096).unwrap();
        assert_eq!(updated.messages(), [Message::user("appended")]);
        let replacement = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"replacement beginning"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"replacement ending"}]}}
"#;
        let temporary = fixture.path().join("replacement.jsonl");
        std::fs::write(&temporary, replacement).unwrap();
        std::fs::rename(&temporary, &path).unwrap();
        let replaced = Reader::conversation_file(
            &path,
            Some(updated.cursor),
            updated.history.file.as_ref(),
            4096,
        )
        .unwrap();
        assert_eq!(
            replaced.messages(),
            [
                Message::user("replacement beginning"),
                Message::user("replacement ending")
            ]
        );
        std::fs::write(&path, appended).unwrap();
        let truncated = Reader::conversation_file(
            &path,
            Some(replaced.cursor),
            replaced.history.file.as_ref(),
            4096,
        )
        .unwrap();
        assert_eq!(truncated.messages(), [Message::user("appended")]);
    }

    #[test]
    fn codex_reader_joins_the_index_to_rollout_metadata() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Casual greeting","updated_at":"2026-10-18T16:16:54.778882Z"}
"#,
        );
        fixture.write(
            "sessions/2026/10/18/rollout-2026-10-18T18-16-34-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
            r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-18T16:16:34.454Z","cwd":"/work/vmux"}}
"#,
        );

        let sessions = Reader::at(fixture.path()).read().unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].sid, "01a14fcc-f46a-7c12-b000-779be98d72ae");
        assert_eq!(sessions[0].cwd, "/work/vmux");
        assert_eq!(sessions[0].name, "Casual greeting");
    }

    #[test]
    fn codex_reader_projects_the_native_archive_state() {
        let fixture = Fixture::new();
        let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
        fixture.write(
            "session_index.jsonl",
            &format!(
                "{{\"id\":\"{sid}\",\"thread_name\":\"Archived task\",\"updated_at\":\"2026-10-18T16:16:54Z\"}}\n"
            ),
        );
        fixture.write(
            &format!("sessions/2026/10/18/rollout-2026-10-18T18-16-34-{sid}.jsonl"),
            &format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"session_id\":\"{sid}\",\"timestamp\":\"2026-10-18T16:16:34Z\",\"cwd\":\"/work/vmux\"}}}}\n"
            ),
        );
        fixture.archive(sid, true, Some(1_760_806_000), 1_760_806_000);

        let archived = Reader::at(fixture.path()).read().unwrap();

        assert_eq!(
            archived[0].archive,
            Some(ArchiveState::Archived(1_760_806_000_000))
        );

        fixture.archive(sid, false, None, 1_760_806_100);
        let active = Reader::at(fixture.path())
            .with_hints(
                archived
                    .iter()
                    .map(|entry| (entry.sid.clone(), entry.created_at))
                    .collect(),
            )
            .read()
            .unwrap();

        assert_eq!(
            active[0].archive,
            Some(ArchiveState::Active(1_760_806_100_000))
        );
    }

    #[test]
    fn codex_writer_updates_the_native_archive_state() {
        let fixture = Fixture::new();
        let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
        fixture.archive(sid, false, None, 1_760_806_000);
        let reader = Reader::at(fixture.path());

        let archived = reader.set_archive(sid, true).unwrap();
        let states = reader.archives().unwrap().unwrap();

        assert!(matches!(archived, ArchiveState::Archived(_)));
        assert_eq!(states.get(sid), Some(&archived));

        let active = reader.set_archive(sid, false).unwrap();
        let states = reader.archives().unwrap().unwrap();

        assert!(matches!(active, ArchiveState::Active(_)));
        assert_eq!(states.get(sid), Some(&active));
    }

    #[test]
    fn codex_reader_loads_visible_conversation_without_starting_the_agent() {
        let fixture = Fixture::new();
        let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
        fixture.write(
            "sessions/2026/10/18/rollout-2026-10-18T18-16-34-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
            r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-18T16:16:34.454Z","cwd":"/work/vmux"}}
{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"hidden"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix session loading"}]}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done"}]}}
{"type":"custom_tool_call_output","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"hidden"}]}}
"#,
        );

        let messages = Reader::at(fixture.path())
            .conversation(
                sid,
                Timestamp::parse("2026-10-18T16:16:34.454Z"),
                None,
                None,
            )
            .unwrap()
            .messages();

        assert_eq!(
            messages,
            vec![
                Message::user("Fix session loading"),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("Done".into())],
                },
            ]
        );
    }

    #[test]
    fn codex_reader_restores_native_tool_activity() {
        let lines = [
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","id":"ctc_1","call_id":"call_exec","name":"exec","input":"const result = await tools.exec_command({\"cmd\":\"git status\"});"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","id":"ctco_1","call_id":"call_exec","output":[{"type":"input_text","text":"Script completed\n"},{"type":"input_text","text":"clean"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call","id":"fc_1","call_id":"call_wait","name":"wait","arguments":"{\"cell_id\":\"98\"}"}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call_output","id":"fco_1","call_id":"call_wait","output":"finished"}}"#,
            r#"{"type":"response_item","payload":{"type":"web_search_call","id":"ws_1","status":"completed","action":{"type":"search","query":"vmux"}}}"#,
            r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"Inspecting the workspace"}]}}"#,
        ];
        let messages = lines
            .into_iter()
            .filter_map(|line| {
                let fallback_id = ConversationIdentity::of(line);
                serde_json::from_str::<CodexConversationLine>(line)
                    .unwrap()
                    .message(fallback_id)
            })
            .collect::<Vec<_>>();

        let search_arguments = match &messages[4] {
            Message::Assistant { blocks } => match &blocks[0] {
                AssistantBlock::ToolUse { args, .. } => args.clone(),
                _ => panic!("search tool"),
            },
            _ => panic!("search message"),
        };
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&search_arguments).unwrap(),
            serde_json::json!({"type":"search", "query":"vmux"})
        );

        assert_eq!(
            messages,
            vec![
                Message::Assistant {
                    blocks: vec![AssistantBlock::ToolUse {
                        call_id: "call_exec".into(),
                        name: "exec".into(),
                        args: r#"const result = await tools.exec_command({"cmd":"git status"});"#
                            .into(),
                        parent_call_id: None,

                        kind: None,
                    }],
                },
                Message::ToolResult {
                    call_id: "call_exec".into(),
                    content: "Script completed\n\nclean".into(),
                    is_error: false,
                },
                Message::Assistant {
                    blocks: vec![AssistantBlock::ToolUse {
                        call_id: "call_wait".into(),
                        name: "wait".into(),
                        args: r#"{"cell_id":"98"}"#.into(),
                        parent_call_id: None,

                        kind: None,
                    }],
                },
                Message::ToolResult {
                    call_id: "call_wait".into(),
                    content: "finished".into(),
                    is_error: false,
                },
                Message::Assistant {
                    blocks: vec![AssistantBlock::ToolUse {
                        call_id: "ws_1".into(),
                        name: "web_search".into(),
                        args: search_arguments,
                        parent_call_id: None,

                        kind: None,
                    }],
                },
                Message::Assistant {
                    blocks: vec![AssistantBlock::Thinking("Inspecting the workspace".into())],
                },
            ]
        );
    }

    #[test]
    fn codex_reader_restores_web_search_without_a_provider_id() {
        let mut decoder = CodexConversationDecoder;
        let messages = decoder.messages(
            r#"{"type":"response_item","payload":{"type":"web_search_call","status":"completed","action":{"type":"search","query":"vmux"}}}"#,
        );

        let Message::Assistant { blocks } = &messages[0] else {
            panic!()
        };
        let AssistantBlock::ToolUse {
            call_id,
            name,
            args,
            ..
        } = &blocks[0]
        else {
            panic!()
        };
        assert!(call_id.starts_with("codex-history-"));
        assert_eq!(name, "web_search");
        assert!(args.contains("vmux"));
    }

    #[test]
    fn codex_reader_ignores_internal_user_envelopes() {
        let lines = [
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<subagent_notification>hidden</subagent_notification>"}],"internal_chat_message_metadata_passthrough":{"content_item_kinds":["multi_agent.subagent_notification"]}}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<codex_internal_context source=\"goal\">hidden</codex_internal_context>"}]}}"#,
        ];

        for line in lines {
            let fallback_id = ConversationIdentity::of(line);
            let line = serde_json::from_str::<CodexConversationLine>(line).unwrap();
            assert!(line.message(fallback_id).is_none());
        }
    }

    #[test]
    fn codex_reader_restores_image_attachments() {
        let fixture = Fixture::new();
        let image = fixture.path().join("screenshot.png");
        std::fs::write(&image, [1, 2, 3]).unwrap();
        let line = serde_json::json!({
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": format!("<image name=[Image #1] path=\"{}\">", image.display())},
                    {"type": "input_image", "image_url": "data:image/png;base64,AQID"},
                    {"type": "input_text", "text": "</image>"},
                    {"type": "input_text", "text": "Review this [Image #1]"}
                ],
                "internal_chat_message_metadata_passthrough": {
                    "content_item_kinds": ["user.text", "user.image", "user.text", "user.text"]
                }
            }
        });
        let line = serde_json::from_value::<CodexConversationLine>(line).unwrap();

        let Some(Message::User { text, attachments }) = line.message("fallback".into()) else {
            panic!()
        };

        assert_eq!(text, "Review this [Image #1]");
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].path, image.to_string_lossy());
        assert_eq!(attachments[0].name, "screenshot.png");
        assert_eq!(attachments[0].mime_type, "image/png");
        assert_eq!(attachments[0].size, 3);
    }

    #[test]
    fn codex_conversation_reads_only_the_bounded_file_tail() {
        let fixture = Fixture::new();
        let path = "sessions/rollout.jsonl";
        fixture.write(
            path,
            &format!(
                "{}\n{}\n{}\n",
                "x".repeat(256),
                r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"old"}]}}"#,
                r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"latest"}]}}"#,
            ),
        );

        let read = Reader::conversation_file(&fixture.path().join(path), None, None, 180).unwrap();

        assert!(read.history.tail);
        let source = std::fs::read_to_string(fixture.path().join(path)).unwrap();
        let latest_offset = source.rfind(r#"{"type":"response_item""#).unwrap() as u64;
        assert_eq!(
            read.history.file.as_ref().unwrap().positions,
            [(latest_offset, 0)]
        );
        assert_eq!(
            read.messages(),
            vec![Message::Assistant {
                blocks: vec![AssistantBlock::Text("latest".into())],
            }]
        );
    }

    #[test]
    fn codex_conversation_resumes_after_the_last_complete_record() {
        let fixture = Fixture::new();
        let path = fixture.path().join("sessions/rollout.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let first = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"first"}]}}"#;
        let second = r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"second"}]}}"#;
        std::fs::write(&path, format!("{first}\n{}", &second[..second.len() / 2])).unwrap();

        let initial = Reader::conversation_file(&path, None, None, 1024).unwrap();

        assert_eq!(initial.messages(), vec![Message::user("first")]);
        assert_eq!(initial.cursor, first.len() as u64 + 1);
        std::fs::write(&path, format!("{first}\n{second}\n")).unwrap();

        let appended = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();

        assert!(!appended.history.tail);
        assert_eq!(
            appended.messages(),
            vec![Message::Assistant {
                blocks: vec![AssistantBlock::Text("second".into())],
            }]
        );
        assert_eq!(appended.cursor, std::fs::metadata(path).unwrap().len());
    }

    #[test]
    fn codex_conversation_batches_incremental_records_without_skipping_them() {
        let fixture = Fixture::new();
        let path = fixture.path().join("sessions/rollout.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let initial = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"initial"}]}}"#;
        std::fs::write(&path, format!("{initial}\n")).unwrap();
        let initial = Reader::conversation_file(&path, None, None, 1024).unwrap();
        let mut content = std::fs::read_to_string(&path).unwrap();
        for index in 0..513 {
            content.push_str(&format!(
                "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"{index}\"}}]}}}}\n"
            ));
        }
        std::fs::write(&path, content).unwrap();

        let first = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();
        let second = Reader::conversation_file(&path, Some(first.cursor), None, 1024).unwrap();

        assert_eq!(first.messages().len(), FileConversation::TAIL_MESSAGES);
        assert!(!first.complete);
        assert_eq!(second.messages(), vec![Message::user("512")]);
        assert!(second.complete);
        assert_eq!(second.cursor, std::fs::metadata(path).unwrap().len());
    }

    #[test]
    fn codex_file_facts_report_real_offsets_after_invalid_records_and_keep_append_identity() {
        let fixture = Fixture::new();
        let path = fixture.path().join("sessions/facts.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let first = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"first"}]}}"#;
        let second = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"second"}]}}"#;
        let mut bytes = vec![b'x'; super::super::PROVIDER_LINE_LIMIT];
        bytes.extend_from_slice(b"\n\xff\n");
        let first_offset = bytes.len() as u64;
        bytes.extend_from_slice(first.as_bytes());
        bytes.push(b'\n');
        let second_offset = bytes.len() as u64;
        bytes.extend_from_slice(second.as_bytes());
        bytes.push(b'\n');
        std::fs::write(&path, &bytes).unwrap();
        let initial = Reader::conversation_file(&path, Some(0), None, 1024).unwrap();
        assert_eq!(
            initial.messages(),
            [Message::user("first"), Message::user("second")]
        );
        let facts = initial.history.file.as_ref().unwrap();
        assert_eq!(facts.positions, [(first_offset, 0), (second_offset, 0)]);
        assert_eq!(facts.cursor, bytes.len() as u64);
        let identity = facts.identity.clone();
        let next_offset = bytes.len() as u64;
        bytes.extend_from_slice(second.as_bytes());
        bytes.push(b'\n');
        std::fs::write(&path, &bytes).unwrap();
        let next = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();
        let facts = next.history.file.as_ref().unwrap();
        assert_eq!(facts.identity, identity);
        assert_eq!(facts.positions, [(next_offset, 0)]);
        assert_eq!(next.messages(), [Message::user("second")]);
        assert_eq!(facts.cursor, bytes.len() as u64);
    }

    #[test]
    fn codex_reader_uses_rollout_activity_after_the_index_timestamp() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Resumed task","updated_at":"1970-01-01T00:00:01Z"}
"#,
        );
        fixture.write(
            "sessions/2026/10/02/rollout-2026-10-02T12-44-37-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
            r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-02T10:44:37.930Z","cwd":"/work/vmux"}}
"#,
        );

        let sessions = Reader::at(fixture.path()).read().unwrap();

        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].updated_at > Timestamp::parse("1970-01-01T00:00:01Z"));
    }

    #[test]
    fn codex_reader_uses_lookup_hints_when_rollout_still_exists() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Updated title","updated_at":"2026-10-21T03:00:00Z"}
"#,
        );
        fixture.write(
            "sessions/2026/10/21/rollout-2026-10-21T02-59-50-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
            "not read while cached\n",
        );
        let previous = ProviderSession {
            sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
            cwd: "/work/vmux".into(),
            created_at: Timestamp::parse("2026-10-21T02:59:50Z"),
            ..Default::default()
        };

        let sessions = Reader::at(fixture.path())
            .with_hints(vec![(previous.sid, previous.created_at)])
            .read()
            .unwrap();

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].name, "Updated title");
    }

    #[test]
    fn codex_reader_drops_cached_metadata_after_rollout_removal() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Removed","updated_at":"2026-10-21T03:00:00Z"}
"#,
        );
        let previous = ProviderSession {
            sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
            cwd: "/work/vmux".into(),
            created_at: Timestamp::parse("2026-10-21T02:59:50Z"),
            ..Default::default()
        };

        let sessions = Reader::at(fixture.path())
            .with_hints(vec![(previous.sid, previous.created_at)])
            .read()
            .unwrap();

        assert!(sessions.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn codex_reader_rejects_a_symlinked_cached_rollout_directory() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Task","updated_at":"2026-10-21T03:00:00Z"}
"#,
        );
        let target = fixture.path().join("rollouts");
        std::fs::create_dir_all(&target).unwrap();
        let date_parent = fixture.path().join("sessions/2026/10");
        std::fs::create_dir_all(&date_parent).unwrap();
        symlink(target, date_parent.join("21")).unwrap();
        let previous = ProviderSession {
            sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
            cwd: "/work/vmux".into(),
            created_at: Timestamp::parse("2026-10-21T02:59:50Z"),
            ..Default::default()
        };

        let result = Reader::at(fixture.path())
            .with_hints(vec![(previous.sid, previous.created_at)])
            .read();

        assert!(result.is_err());
    }

    #[test]
    fn codex_reader_rejects_filename_identity_spoofing() {
        let fixture = Fixture::new();
        fixture.write(
            "session_index.jsonl",
            r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Task","updated_at":"2026-10-21T03:00:00Z"}
"#,
        );
        fixture.write(
            "sessions/rollout-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
            r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-000000000000","timestamp":"2026-10-21T02:00:00Z","cwd":"/spoofed"}}
"#,
        );

        let sessions = Reader::at(fixture.path()).read().unwrap();

        assert!(sessions.is_empty());
    }
}
