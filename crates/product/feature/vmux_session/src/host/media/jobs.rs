use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use super::hydration::AttachmentMedia;
use super::search::ComposerFileQuery;
use crate::event::{ChatMediaEntries, ChatMediaEntry};
use crate::platform::{Host, SessionPlatform};

pub(super) struct MediaJobsPlugin;

impl Plugin for MediaJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ChatMediaListOutcome>::default(),
            BlockingTaskPlugin::<ChatMediaPreviewOutcome>::default(),
            BlockingTaskPlugin::<ClipboardImageOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_list,
                submit_composer_file_query,
                submit_preview,
                submit_clipboard_image,
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingChatMediaList {
    pub(super) request_id: u64,
    pub(super) query: String,
}

#[derive(Component, Clone)]
pub(super) struct PendingComposerFileQuery {
    pub(super) request_id: u64,
    pub(super) root: PathBuf,
    pub(super) query: String,
}

#[derive(Component)]
pub(super) struct ChatMediaListOutcome(pub(super) ChatMediaEntries);

#[derive(Component, Clone)]
pub(super) struct PendingChatMediaPreview(pub(super) ChatMediaEntries);

#[derive(Component)]
pub(super) struct ChatMediaPreviewOutcome(pub(super) ChatMediaEntries);

#[derive(Component, Clone)]
pub(super) struct PendingClipboardImage;

#[derive(Component)]
pub(super) struct ClipboardImageOutcome(pub(super) Option<PathBuf>);

type PendingListQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingChatMediaList,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ChatMediaListOutcome>>,
    ),
>;

type PendingComposerQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingComposerFileQuery,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ChatMediaListOutcome>>,
    ),
>;

type PendingPreviewQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingChatMediaPreview,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ChatMediaPreviewOutcome>>,
    ),
>;

type PendingClipboardQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static OperationState),
    (
        With<Operation>,
        With<PendingClipboardImage>,
        Without<BlockingTaskRunning<ClipboardImageOutcome>>,
    ),
>;

struct MediaDirectoryFilter<'a>(&'a str);

impl TryFrom<MediaDirectoryFilter<'_>> for (PathBuf, PathBuf, String) {
    type Error = ();

    fn try_from(filter: MediaDirectoryFilter<'_>) -> Result<Self, Self::Error> {
        let query = filter.0;
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or(())?;
        let candidate = if let Some(rest) = query.strip_prefix("file://") {
            PathBuf::from(
                percent_encoding::percent_decode_str(rest)
                    .decode_utf8_lossy()
                    .as_ref(),
            )
        } else if let Some(rest) = query.strip_prefix("~/") {
            home.join(
                percent_encoding::percent_decode_str(rest)
                    .decode_utf8_lossy()
                    .as_ref(),
            )
        } else if query == "~" {
            home.clone()
        } else {
            let path = PathBuf::from(
                percent_encoding::percent_decode_str(query)
                    .decode_utf8_lossy()
                    .as_ref(),
            );
            if path.is_absolute() {
                path
            } else {
                home.join(path)
            }
        };
        let query_is_dir = query.is_empty() || query.ends_with('/') || candidate.is_dir();
        let (directory, filter) = if query_is_dir {
            (candidate, String::new())
        } else {
            (
                candidate
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| home.clone()),
                candidate
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
            )
        };
        let home = home.canonicalize().map_err(|_| ())?;
        let directory = directory.canonicalize().map_err(|_| ())?;
        directory
            .starts_with(&home)
            .then_some((home, directory, filter))
            .ok_or(())
    }
}

fn submit_list(pending: PendingListQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let request_id = request.request_id;
        let query = request.query.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let Ok((home, directory, filter)) =
                <(PathBuf, PathBuf, String)>::try_from(MediaDirectoryFilter(&query))
            else {
                return ChatMediaListOutcome(ChatMediaEntries {
                    request_id,
                    query,
                    entries: Vec::new(),
                });
            };
            let mut entries = Vec::new();
            if let Ok(read) = std::fs::read_dir(&directory) {
                for entry in read.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.')
                        || (!filter.is_empty() && !name.to_ascii_lowercase().contains(&filter))
                    {
                        continue;
                    }
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if file_type.is_symlink() || (!file_type.is_dir() && !file_type.is_file()) {
                        continue;
                    }
                    let is_dir = file_type.is_dir();
                    let mime_type = if is_dir {
                        String::new()
                    } else {
                        AttachmentMedia(&path).mime()
                    };
                    if !is_dir
                        && !mime_type.starts_with("image/")
                        && !mime_type.starts_with("audio/")
                        && !mime_type.starts_with("video/")
                        && mime_type != "application/pdf"
                    {
                        continue;
                    }
                    let parent = path
                        .parent()
                        .and_then(|parent| parent.strip_prefix(&home).ok())
                        .map(|parent| {
                            if parent.as_os_str().is_empty() {
                                "~".to_string()
                            } else {
                                format!("~/{}", parent.to_string_lossy())
                            }
                        })
                        .unwrap_or_else(|| "~".to_string());
                    entries.push(ChatMediaEntry {
                        path: path.to_string_lossy().into_owned(),
                        name,
                        parent,
                        mime_type,
                        is_dir,
                        preview_data_url: String::new(),
                    });
                }
            }
            entries.sort_by(|a, b| {
                b.is_dir.cmp(&a.is_dir).then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
            });
            entries.truncate(100);
            ChatMediaListOutcome(ChatMediaEntries {
                request_id,
                query,
                entries,
            })
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingChatMediaList>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_composer_file_query(
    pending: PendingComposerQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let request_id = request.request_id;
        let root = request.root.clone();
        let query = request.query.clone();
        if submit.spawn(entity, Lane::Short, move || {
            ChatMediaListOutcome(ComposerFileQuery::new(request_id, root, query).execute())
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingComposerFileQuery>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_preview(
    pending: PendingPreviewQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut entries = request.0.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let mut remaining_thumbnail_bytes = crate::MediaThumbnail::TOTAL_LIMIT;
            for entry in &mut entries.entries {
                if entry.is_dir || !entry.mime_type.starts_with("image/") {
                    continue;
                }
                let Ok(metadata) = std::fs::symlink_metadata(&entry.path) else {
                    continue;
                };
                if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                    continue;
                }
                let source_size = metadata.len();
                if source_size > remaining_thumbnail_bytes {
                    continue;
                }
                entry.preview_data_url =
                    AttachmentMedia(Path::new(&entry.path)).thumbnail_data_url(source_size);
                if !entry.preview_data_url.is_empty() {
                    remaining_thumbnail_bytes =
                        remaining_thumbnail_bytes.saturating_sub(source_size);
                }
            }
            ChatMediaPreviewOutcome(entries)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingChatMediaPreview>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_clipboard_image(
    pending: PendingClipboardQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if submit.spawn(entity, Lane::Short, || {
            let path = (|| -> Option<PathBuf> {
                if let Some(path) = vmux_ecs::clipboard::Clipboard::image_file_path() {
                    return Some(PathBuf::from(path));
                }
                let png = vmux_ecs::clipboard::Clipboard::read_image_png().or_else(|| {
                    vmux_ecs::clipboard::Clipboard::read_image_tiff()
                        .and_then(|bytes| Vec::try_from(ClipboardTiff(&bytes)).ok())
                })?;
                let base = std::env::var_os("XDG_CACHE_HOME")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| {
                        std::env::var_os("HOME")
                            .filter(|value| !value.is_empty())
                            .map(|home| PathBuf::from(home).join(".cache"))
                    })
                    .unwrap_or_else(std::env::temp_dir);
                let directory = base.join("vmux/prompt-attachments");
                std::fs::create_dir_all(&directory).ok()?;
                let meta = std::fs::symlink_metadata(&directory).ok()?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return None;
                }
                Host::restrict_directory(&directory).ok()?;
                let path = directory.join(format!("clipboard-{}.png", uuid::Uuid::new_v4()));
                vmux_path::AtomicFile::write_private(&path, &png).ok()?;
                Some(path)
            })();
            ClipboardImageOutcome(path)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingClipboardImage>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ClipboardTiff<'a>(pub(super) &'a [u8]);

impl TryFrom<ClipboardTiff<'_>> for Vec<u8> {
    type Error = ();

    fn try_from(bytes: ClipboardTiff<'_>) -> Result<Self, Self::Error> {
        let image = image::load_from_memory_with_format(bytes.0, image::ImageFormat::Tiff)
            .map_err(|_| ())?;
        let mut output = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|_| ())?;
        Ok(output.into_inner())
    }
}
