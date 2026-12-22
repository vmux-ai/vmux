use std::fs::{File, Metadata, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vmux_job::Job;
use vmux_session::AgentFamily;
use vmux_session::history::{Boundary as HistoryBoundary, FileFacts};

use crate::host::external::state::{NativeReaders, SourceKind};
use crate::host::external::{ConversationSource, SourcePaths, codex, conversation, vibe};

#[derive(Clone)]
pub(in crate::host::external) struct ConversationBeforeJob {
    pub(in crate::host::external) source: ConversationSource,
    pub(in crate::host::external) path: PathBuf,
    pub(in crate::host::external) boundary: HistoryBoundary,
    pub(in crate::host::external) known: FileFacts,
}

impl Job for ConversationBeforeJob {
    type Output = Result<conversation::ReadResult, String>;

    fn run(self) -> Self::Output {
        let file = OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        let family = AgentFamily::of(self.source.kind.trim_start_matches("acp:"));
        match SourceKind::try_from(&family).ok() {
            Some(SourceKind::Codex) => codex::Reader::before_open(
                &self.path,
                file,
                metadata,
                self.boundary,
                Some(&self.known),
            ),
            Some(SourceKind::Claude | SourceKind::Vibe) => {
                conversation::FileConversation::new(&self.path).before_open(
                    file,
                    metadata,
                    self.boundary,
                    Some(&self.known),
                    conversation::ChatDecoder,
                )
            }
            None => Err("unsupported history source".into()),
        }
    }
}

#[derive(Clone)]
pub(in crate::host::external) struct ConversationReadJob {
    pub(in crate::host::external) source: ConversationSource,
    pub(in crate::host::external) paths: SourcePaths,
    pub(in crate::host::external) cursor: Option<u64>,
    pub(in crate::host::external) native: NativeReaders,
    pub(in crate::host::external) hint: Option<PathBuf>,
    pub(in crate::host::external) known: Option<FileFacts>,
}

impl Job for ConversationReadJob {
    type Output = Result<conversation::ReadResult, String>;

    fn run(self) -> Self::Output {
        let source = SourceKind::try_from(&AgentFamily::of(
            self.source.kind.strip_prefix("acp:").unwrap_or_default(),
        ))
        .map_err(|_| "unsupported history source")?;
        let known = self.known.as_ref();
        let tail = conversation::FileConversation::TAIL_BYTES;
        let open_conversation = |path: &Path| -> Result<(File, Metadata), String> {
            let file = OpenOptions::new()
                .read(true)
                .open(path)
                .map_err(|error| error.to_string())?;
            let metadata = file.metadata().map_err(|error| error.to_string())?;
            Ok((file, metadata))
        };
        let read = match source {
            SourceKind::Codex => {
                let path = match self.hint {
                    Some(path) => Some(path),
                    None => codex::Reader::at(&self.paths.codex).locate_rollout(
                        &self.source.sid,
                        self.source.created_at,
                        |path| OpenOptions::new().read(true).open(path),
                    )?,
                };
                let Some(path) = path else {
                    return Ok(conversation::ReadResult::empty(self.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                codex::Reader::conversation_open(&path, file, metadata, self.cursor, known, tail)?
            }
            SourceKind::Claude => {
                let claude_projects = self.paths.claude.join("projects");
                let Some(path) =
                    self.hint.or(conversation::SessionFiles(&claude_projects)
                        .locate(&self.source.sid, false)?)
                else {
                    return Ok(conversation::ReadResult::empty(self.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                conversation::FileConversation::new(&path).read_open(
                    file,
                    metadata,
                    self.cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
            SourceKind::Vibe => {
                let root = std::env::var_os("MISTRAL_VIBE_SESSION_ROOT")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| self.paths.vibe.join("logs/session"));
                if root.join("unified").join(&self.source.sid).is_dir() {
                    return vibe::Reader::conversation(
                        &root,
                        &self.source.sid,
                        &self.native,
                        |program, args| {
                            Command::new(program)
                                .args(args)
                                .stdin(Stdio::piped())
                                .stdout(Stdio::piped())
                                .stderr(Stdio::null())
                                .spawn()
                        },
                    );
                }
                let Some(path) = self
                    .hint
                    .or(conversation::SessionFiles(&root).locate(&self.source.sid, true)?)
                else {
                    return Ok(conversation::ReadResult::empty(self.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                conversation::FileConversation::new(&path).read_open(
                    file,
                    metadata,
                    self.cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
        };
        Ok(read)
    }
}
