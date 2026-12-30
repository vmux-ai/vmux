use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentAttachment, ApprovalDecision};
use vmux_api::session::RemoteMediaEntry;
use vmux_contract::session::SessionId;

use self::files::{Directory, Home};
use super::remote::{RemoteSet, Response, Waiting};

mod browse;
mod files;
mod preview;
mod prompt;
mod session;

pub(super) struct RemoteMediaPlugin;

impl Plugin for RemoteMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            session::SessionPlugin,
            prompt::PromptPlugin,
            browse::BrowsePlugin,
            preview::PreviewPlugin,
        ))
        .configure_sets(
            Update,
            (
                CollectPhase::Session,
                CollectPhase::Prompt,
                CollectPhase::Browse,
                CollectPhase::Preview,
            )
                .chain()
                .in_set(RemoteSet::Collect),
        )
        .configure_sets(
            Update,
            (
                SubmitPhase::Validate,
                SubmitPhase::Session,
                SubmitPhase::PromptFile,
                SubmitPhase::Browse,
                SubmitPhase::Preview,
                SubmitPhase::PromptInput,
            )
                .chain()
                .in_set(RemoteSet::Submit),
        )
        .add_systems(Update, close_directory.in_set(RemoteSet::Clean));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CollectPhase {
    Session,
    Prompt,
    Browse,
    Preview,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SubmitPhase {
    Validate,
    Session,
    PromptFile,
    Browse,
    Preview,
    PromptInput,
}

#[derive(Component)]
pub(super) struct Sessions;
#[derive(Component)]
pub(super) struct Attach;
#[derive(Component)]
pub(super) struct Cancel;
#[derive(Component)]
pub(super) struct Approve {
    pub call_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Component)]
pub(super) struct Prompt {
    text: String,
    context: Option<String>,
    paths: Vec<PathBuf>,
    attachments: Vec<AgentAttachment>,
    preferred_mode: Option<String>,
    total: u64,
    phase: PromptPhase,
}

enum PromptPhase {
    Validate,
    Home,
    Files,
    Input,
}

impl Prompt {
    const MAX_PROMPT_BYTES: usize = 64 * 1024;
    const MAX_ATTACHMENTS: usize = 16;
    const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;
    const MAX_ATTACHMENT_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
}

impl From<(String, Option<String>, Vec<AgentAttachment>, Option<String>)> for Prompt {
    fn from(
        (text, context, attachments, preferred_mode): (
            String,
            Option<String>,
            Vec<AgentAttachment>,
            Option<String>,
        ),
    ) -> Self {
        let mut paths = Vec::new();
        for attachment in attachments {
            paths.push(PathBuf::from(attachment.path));
        }
        Self {
            text,
            context,
            paths,
            attachments: Vec::new(),
            preferred_mode,
            total: 0,
            phase: PromptPhase::Validate,
        }
    }
}

#[derive(Component)]
pub(super) struct Media {
    query: String,
    filter: String,
    directory: Option<PathBuf>,
    entries: Vec<RemoteMediaEntry>,
    preview: usize,
    remaining: u64,
    phase: MediaPhase,
}

enum MediaPhase {
    Lookup,
    Home,
    Candidate,
    Directory,
    Open,
    Read,
    Details,
    Preview,
}

impl Media {
    const MAX_MEDIA_QUERY_BYTES: usize = 4 * 1024;
    const MEDIA_THUMBNAIL_SOURCE_LIMIT: u64 = 25 * 1024 * 1024;
    const MEDIA_THUMBNAIL_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
    const MEDIA_THUMBNAIL_MAX_EDGE: u32 = 512;
}

impl From<String> for Media {
    fn from(query: String) -> Self {
        Self {
            query,
            filter: String::new(),
            directory: None,
            entries: Vec::new(),
            preview: 0,
            remaining: Media::MEDIA_THUMBNAIL_TOTAL_LIMIT,
            phase: MediaPhase::Lookup,
        }
    }
}

struct MediaCandidate<'a>(&'a Media, &'a Path);

impl From<MediaCandidate<'_>> for PathBuf {
    fn from(candidate: MediaCandidate<'_>) -> Self {
        if let Some(rest) = candidate.0.query.strip_prefix("file://") {
            return PathBuf::from(PercentEncodedPath(rest));
        }
        if let Some(rest) = candidate.0.query.strip_prefix("~/") {
            return candidate.1.join(PathBuf::from(PercentEncodedPath(rest)));
        }
        if candidate.0.query == "~" {
            return candidate.1.to_path_buf();
        }
        let path = PathBuf::from(PercentEncodedPath(&candidate.0.query));
        if path.is_absolute() {
            path
        } else {
            candidate.1.join(path)
        }
    }
}

struct PercentEncodedPath<'a>(&'a str);

impl From<PercentEncodedPath<'_>> for PathBuf {
    fn from(encoded: PercentEncodedPath<'_>) -> Self {
        let bytes = encoded.0.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(high), Some(low)) = (
                    char::from(bytes[index + 1]).to_digit(16),
                    char::from(bytes[index + 2]).to_digit(16),
                )
            {
                decoded.push(((high << 4) | low) as u8);
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        PathBuf::from(String::from_utf8_lossy(&decoded).into_owned())
    }
}

#[derive(Component)]
struct DirectoryLease(Arc<Directory>);
#[derive(Component)]
struct SessionsIo;
#[derive(Component)]
struct LookupIo;
#[derive(Component)]
struct InputIo;
#[derive(Component)]
struct HomeIo;
#[derive(Component)]
struct PromptFileIo;
#[derive(Component)]
struct MediaFileIo;
#[derive(Component)]
struct DirectoryIo;
#[derive(Component)]
struct BatchIo;
#[derive(Component)]
struct PreviewIo(usize);
#[derive(Component)]
struct DetailsIo;

fn close_directory(
    operations: Populated<Entity, (With<Response>, Without<Waiting>)>,
    mut commands: Commands,
) {
    for entity in &operations {
        commands.entity(entity).remove::<(
            DirectoryLease,
            Prompt,
            Media,
            Home,
            Sessions,
            Attach,
            Cancel,
            Approve,
            SessionId,
        )>();
    }
}
