use std::fs::{File, Metadata, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

impl TryFrom<ConversationBeforeJob> for conversation::ReadResult {
    type Error = String;

    fn try_from(job: ConversationBeforeJob) -> Result<Self, Self::Error> {
        let file = OpenOptions::new()
            .read(true)
            .open(&job.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        let family = AgentFamily::of(job.source.kind.trim_start_matches("acp:"));
        match SourceKind::try_from(&family).ok() {
            Some(SourceKind::Codex) => codex::Reader::before_open(
                &job.path,
                file,
                metadata,
                job.boundary,
                Some(&job.known),
            ),
            Some(SourceKind::Claude | SourceKind::Vibe) => {
                conversation::FileConversation::new(&job.path).before_open(
                    file,
                    metadata,
                    job.boundary,
                    Some(&job.known),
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
    pub(in crate::host::external) vibe_session_root: Option<PathBuf>,
    pub(in crate::host::external) cursor: Option<u64>,
    pub(in crate::host::external) native: NativeReaders,
    pub(in crate::host::external) hint: Option<PathBuf>,
    pub(in crate::host::external) known: Option<FileFacts>,
}

impl TryFrom<ConversationReadJob> for conversation::ReadResult {
    type Error = String;

    fn try_from(job: ConversationReadJob) -> Result<Self, Self::Error> {
        let source = SourceKind::try_from(&AgentFamily::of(
            job.source.kind.strip_prefix("acp:").unwrap_or_default(),
        ))
        .map_err(|_| "unsupported history source")?;
        let known = job.known.as_ref();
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
                let path = match job.hint {
                    Some(path) => Some(path),
                    None => codex::Reader::at(&job.paths.codex).locate_rollout(
                        &job.source.sid,
                        job.source.created_at,
                        |path| OpenOptions::new().read(true).open(path),
                    )?,
                };
                let Some(path) = path else {
                    return Ok(conversation::ReadResult::empty(job.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                codex::Reader::conversation_open(&path, file, metadata, job.cursor, known, tail)?
            }
            SourceKind::Claude => {
                let claude_projects = job.paths.claude.join("projects");
                let Some(path) =
                    job.hint.or(conversation::SessionFiles(&claude_projects)
                        .locate(&job.source.sid, false)?)
                else {
                    return Ok(conversation::ReadResult::empty(job.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                conversation::FileConversation::new(&path).read_open(
                    file,
                    metadata,
                    job.cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
            SourceKind::Vibe => {
                let root = job
                    .vibe_session_root
                    .unwrap_or_else(|| job.paths.vibe.join("logs/session"));
                if root.join("unified").join(&job.source.sid).is_dir() {
                    return vibe::Reader::conversation(
                        &root,
                        &job.source.sid,
                        &job.native,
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
                let Some(path) = job
                    .hint
                    .or(conversation::SessionFiles(&root).locate(&job.source.sid, true)?)
                else {
                    return Ok(conversation::ReadResult::empty(job.cursor));
                };
                let (file, metadata) = open_conversation(&path)?;
                conversation::FileConversation::new(&path).read_open(
                    file,
                    metadata,
                    job.cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
        };
        Ok(read)
    }
}
