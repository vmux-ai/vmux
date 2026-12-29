use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationBundle, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake,
    Lane,
};
use vmux_path::LinkMetadata;

use super::super::session::ChatAttachmentProjection;
use super::video::{Source as VideoSource, VideoServer, VideoServerHandle, VideoServerStart};
use crate::event::{ChatAttachment, ChatItem, ChatSnapshot, ChatTranscriptState};

pub(super) struct ChatAttachmentJobsPlugin;

impl Plugin for ChatAttachmentJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<ChatAttachmentOutcome>::default())
            .add_observer(spawn_attachment_task)
            .add_systems(Update, submit_attachments.in_set(JobSet::Submit));
    }
}

#[derive(Component)]
pub(crate) struct ChatAttachmentTask {
    pub(super) webview: Entity,
    pub(super) delivery: ChatAttachmentDelivery,
    pub(super) paths: Vec<String>,
}

#[derive(Component, Clone)]
pub(super) struct PendingChatAttachment {
    pub(super) delivery: ChatAttachmentDelivery,
    pub(super) paths: Vec<PathBuf>,
    pub(super) video_server: Option<VideoServerHandle>,
}

#[derive(Component)]
pub(super) struct ChatAttachmentOutcome(pub(super) AttachmentResult);

#[derive(Default)]
pub(super) struct AttachmentResult {
    pub(super) attachments: Vec<ChatAttachment>,
    pub(super) videos: std::collections::HashMap<String, VideoSource>,
}

#[derive(Clone, Copy)]
pub(super) enum ChatAttachmentDelivery {
    Selected,
    Hydrated,
}

#[derive(EntityEvent)]
pub(super) struct SpawnAttachmentTask {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) delivery: ChatAttachmentDelivery,
    pub(super) paths: Vec<PathBuf>,
}

fn spawn_attachment_task(
    trigger: On<SpawnAttachmentTask>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    runtime: Res<vmux_ecs::TokioRuntime>,
    mut video_servers: Query<&mut VideoServer>,
    mut commands: Commands,
) {
    let paths = &trigger.paths;
    if paths.is_empty() {
        return;
    }
    let delivery = trigger.delivery;
    let requested = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let needs_video = matches!(delivery, ChatAttachmentDelivery::Hydrated)
        && paths.iter().any(|path| {
            vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
                == Some(vmux_api::media::MediaKind::Video)
        });
    let video_server = if needs_video && let Ok(mut video_server) = video_servers.single_mut() {
        if video_server.state.is_none() {
            match <(VideoServerHandle, vmux_ecs::TokioTaskHandle)>::try_from(VideoServerStart(
                runtime.clone(),
            )) {
                Ok((handle, task)) => {
                    video_server.state = Some(Ok(handle));
                    video_server.task = Some(task);
                }
                Err(error) => {
                    video_server.state = Some(Err(error.to_string()));
                }
            }
        }
        video_server
            .state
            .as_ref()
            .and_then(|state| state.as_ref().ok())
            .cloned()
    } else {
        None
    };
    commands.spawn((
        OperationBundle::named("session.chat_attachment"),
        ChatAttachmentTask {
            webview: trigger.webview,
            delivery,
            paths: requested,
        },
        PendingChatAttachment {
            delivery,
            paths: paths.clone(),
            video_server,
        },
    ));
    if let Some(wake) = &wake {
        wake.0.wake_by_ref();
    }
}

fn submit_attachments(
    pending: Populated<
        (Entity, &PendingChatAttachment, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ChatAttachmentOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let delivery = request.delivery;
        let paths = request.paths.clone();
        let video_server = request.video_server.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let read_attachment = |path: &Path| -> Option<ChatAttachment> {
                    let metadata = LinkMetadata::try_from(path).ok()?.0;
                    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                        return None;
                    }
                    let name = path.file_name()?.to_string_lossy().into_owned();
                    let mime_type = AttachmentMedia(path).mime();
                    Some(ChatAttachment {
                        path: path.to_string_lossy().into_owned(),
                        name,
                        mime_type,
                        size: metadata.len(),
                        preview_data_url: String::new(),
                        media_url: String::new(),
                    })
                };
                let mut result = AttachmentResult::default();
                for path in paths {
                    if matches!(delivery, ChatAttachmentDelivery::Hydrated)
                        && vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
                            == Some(vmux_api::media::MediaKind::Video)
                    {
                        let local = VideoSource::path(&path.to_string_lossy());
                        let Some(mut attachment) = read_attachment(&local) else {
                            continue;
                        };
                        let Some(server) = video_server.as_ref() else {
                            continue;
                        };
                        let Ok(source) = server.open(&local) else {
                            continue;
                        };
                        attachment.path = path.to_string_lossy().into_owned();
                        attachment.media_url = source.url();
                        result.videos.insert(attachment.path.clone(), source);
                        result.attachments.push(attachment);
                        continue;
                    }
                    let attachment = match delivery {
                        ChatAttachmentDelivery::Hydrated => {
                            read_attachment(&path).and_then(|mut attachment| {
                                if !attachment.mime_type.starts_with("image/") {
                                    return None;
                                }
                                attachment.preview_data_url =
                                    AttachmentMedia(Path::new(&attachment.path))
                                        .thumbnail_data_url(attachment.size);
                                (!attachment.preview_data_url.is_empty()).then_some(attachment)
                            })
                        }
                        ChatAttachmentDelivery::Selected => read_attachment(&path),
                    };
                    if let Some(attachment) = attachment {
                        result.attachments.push(attachment);
                    }
                }
                ChatAttachmentOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingChatAttachment>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HydratedTranscript(pub(crate) bool);

impl From<(&ChatAttachmentProjection, &mut ChatTranscriptState)> for HydratedTranscript {
    fn from((projection, state): (&ChatAttachmentProjection, &mut ChatTranscriptState)) -> Self {
        let mut changed = false;
        for item in &mut state.items {
            let ChatItem::User {
                text, attachments, ..
            } = item
            else {
                continue;
            };
            let previous = attachments.len();
            vmux_api::prompt_media::PromptMediaPaths(text).append_videos(attachments);
            changed |= previous != attachments.len();
            for attachment in attachments {
                let Some(preview) = projection.previews.get(&attachment.path) else {
                    continue;
                };
                if attachment.preview_data_url.is_empty() && !preview.preview_data_url.is_empty() {
                    attachment
                        .preview_data_url
                        .clone_from(&preview.preview_data_url);
                    changed = true;
                }
                if attachment.media_url.is_empty() && !preview.media_url.is_empty() {
                    attachment.media_url.clone_from(&preview.media_url);
                    changed = true;
                }
            }
        }
        Self(changed)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HydratedSnapshot(pub(crate) bool);

impl From<(&ChatAttachmentProjection, &mut ChatSnapshot)> for HydratedSnapshot {
    fn from((projection, snapshot): (&ChatAttachmentProjection, &mut ChatSnapshot)) -> Self {
        let mut changed = false;
        for prompt in &mut snapshot.queued {
            let previous = prompt.attachments.len();
            vmux_api::prompt_media::PromptMediaPaths(&prompt.text)
                .append_videos(&mut prompt.attachments);
            changed |= previous != prompt.attachments.len();
            for attachment in &mut prompt.attachments {
                let Some(preview) = projection.previews.get(&attachment.path) else {
                    continue;
                };
                if attachment.preview_data_url.is_empty() && !preview.preview_data_url.is_empty() {
                    attachment
                        .preview_data_url
                        .clone_from(&preview.preview_data_url);
                    changed = true;
                }
                if attachment.media_url.is_empty() && !preview.media_url.is_empty() {
                    attachment.media_url.clone_from(&preview.media_url);
                    changed = true;
                }
            }
        }
        Self(changed)
    }
}

pub(crate) struct HydrationPaths<'a>(
    pub(crate) &'a ChatAttachmentProjection,
    pub(crate) &'a ChatTranscriptState,
    pub(crate) &'a ChatSnapshot,
);

impl From<HydrationPaths<'_>> for Vec<String> {
    fn from(HydrationPaths(projection, transcript, snapshot): HydrationPaths<'_>) -> Self {
        let mut paths = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let groups = std::iter::once(projection.selected.as_slice())
            .chain(transcript.items.iter().filter_map(|item| match item {
                ChatItem::User { attachments, .. } => Some(attachments.as_slice()),
                _ => None,
            }))
            .chain(
                snapshot
                    .queued
                    .iter()
                    .map(|prompt| prompt.attachments.as_slice()),
            );
        for attachments in groups {
            for attachment in attachments {
                if !(attachment.mime_type.starts_with("image/")
                    || attachment.mime_type.starts_with("video/"))
                    || !attachment.preview_data_url.is_empty()
                    || !attachment.media_url.is_empty()
                    || projection.resolved.contains(&attachment.path)
                    || projection.pending.contains(&attachment.path)
                    || !seen.insert(attachment.path.clone())
                {
                    continue;
                }
                paths.push(attachment.path.clone());
            }
        }
        paths
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AttachmentMedia<'a>(pub(crate) &'a Path);

impl AttachmentMedia<'_> {
    pub(crate) fn mime(self) -> String {
        vmux_api::media::MediaKind::attachment_mime(&self.0.to_string_lossy()).to_string()
    }

    pub(crate) fn thumbnail_data_url(self, source_size: u64) -> String {
        if source_size > crate::MediaThumbnail::SOURCE_LIMIT {
            return String::new();
        }
        crate::MediaThumbnail::read(
            self.0,
            crate::MediaThumbnail::SOURCE_LIMIT,
            crate::MediaThumbnail::MAX_EDGE,
        )
    }
}
