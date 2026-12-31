use std::path::{Path, PathBuf};

use vmux_contract::session::AgentFamily;
use vmux_contract::session::history::{Boundary as HistoryBoundary, FileFacts};
use vmux_path::ReadOnlyFile;

use crate::host::external::state::{NativeReaders, SourceKind};
use crate::host::external::{ConversationSource, SourcePaths, codex, conversation};
use crate::storage::{OpenedFileMetadata, PipedChild};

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
        let OpenedFileMetadata(file, metadata) = OpenedFileMetadata::try_from(job.path.as_path())?;
        let family = AgentFamily::from(job.source.kind.trim_start_matches("acp:"));
        match SourceKind::try_from(&family).ok() {
            Some(SourceKind::Codex) => Self::try_from(conversation::FilePagination {
                path: &job.path,
                file,
                metadata,
                boundary: job.boundary,
                known: Some(&job.known),
                decoder: |line: &str| Vec::from(codex::CodexLine(line)),
            }),
            Some(SourceKind::Claude | SourceKind::Vibe) => {
                Self::try_from(conversation::FilePagination {
                    path: &job.path,
                    file,
                    metadata,
                    boundary: job.boundary,
                    known: Some(&job.known),
                    decoder: |line: &str| Vec::from(conversation::ChatLine(line)),
                })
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
        let source = SourceKind::try_from(&AgentFamily::from(
            job.source.kind.strip_prefix("acp:").unwrap_or_default(),
        ))
        .map_err(|_| "unsupported history source")?;
        let known = job.known.as_ref();
        let tail = conversation::FileConversation::TAIL_BYTES;
        let read = match source {
            SourceKind::Codex => {
                let sessions = job.paths.codex.join("sessions");
                let path = match job.hint {
                    Some(path) => Some(path),
                    None => Option::<PathBuf>::try_from(codex::RolloutLocator {
                        sessions: &sessions,
                        sid: &job.source.sid,
                        created_at: job.source.created_at,
                        open_file: |path: &Path| ReadOnlyFile::try_from(path).map(|file| file.0),
                    })?,
                };
                let Some(path) = path else {
                    return Ok(Self::from(job.cursor));
                };
                let OpenedFileMetadata(file, metadata) =
                    OpenedFileMetadata::try_from(path.as_path())?;
                Self::try_from(conversation::FileReadOpen {
                    path: &path,
                    file,
                    metadata,
                    cursor: job.cursor,
                    known,
                    tail_bytes: tail,
                    decoder: |line: &str| Vec::from(codex::CodexLine(line)),
                })?
            }
            SourceKind::Claude => {
                let claude_projects = job.paths.claude.join("projects");
                let Some(path) =
                    job.hint
                        .or(Option::<PathBuf>::try_from(conversation::SessionFiles {
                            root: &claude_projects,
                            sid: &job.source.sid,
                            metadata: false,
                        })?)
                else {
                    return Ok(Self::from(job.cursor));
                };
                let OpenedFileMetadata(file, metadata) =
                    OpenedFileMetadata::try_from(path.as_path())?;
                Self::try_from(conversation::FileReadOpen {
                    path: &path,
                    file,
                    metadata,
                    cursor: job.cursor,
                    known,
                    tail_bytes: tail,
                    decoder: |line: &str| Vec::from(conversation::ChatLine(line)),
                })?
            }
            SourceKind::Vibe => {
                let root = job
                    .vibe_session_root
                    .unwrap_or_else(|| job.paths.vibe.join("logs/session"));
                if root.join("unified").join(&job.source.sid).is_dir() {
                    return Self::try_from((
                        root.as_path(),
                        job.source.sid.as_str(),
                        &job.native,
                        |program: &Path, args: &[&str]| {
                            PipedChild::try_from((program, args)).map(|child| child.0)
                        },
                    ));
                }
                let Some(path) =
                    job.hint
                        .or(Option::<PathBuf>::try_from(conversation::SessionFiles {
                            root: &root,
                            sid: &job.source.sid,
                            metadata: true,
                        })?)
                else {
                    return Ok(Self::from(job.cursor));
                };
                let OpenedFileMetadata(file, metadata) =
                    OpenedFileMetadata::try_from(path.as_path())?;
                Self::try_from(conversation::FileReadOpen {
                    path: &path,
                    file,
                    metadata,
                    cursor: job.cursor,
                    known,
                    tail_bytes: tail,
                    decoder: |line: &str| Vec::from(conversation::ChatLine(line)),
                })?
            }
        };
        Ok(read)
    }
}
