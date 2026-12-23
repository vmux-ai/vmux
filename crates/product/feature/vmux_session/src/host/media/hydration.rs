use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_job::Job;

use super::super::session::ChatAttachmentProjection;
use super::video::{Source as VideoSource, VideoServer, VideoServerHandle, VideoServerStart};
use crate::event::{ChatAttachment, ChatItem, ChatSnapshot, ChatTranscriptState};

#[derive(Component)]
pub(crate) struct ChatAttachmentTask {
    pub(super) webview: Entity,
    pub(super) delivery: ChatAttachmentDelivery,
    pub(super) paths: Vec<String>,
    pub(super) task: Task<AttachmentResult>,
}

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

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct AttachmentTasks<'w, 's> {
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
    runtime: Res<'w, vmux_ecs::TokioRuntime>,
    video_server: ResMut<'w, VideoServer>,
    pub(super) commands: Commands<'w, 's>,
}

impl AttachmentTasks<'_, '_> {
    pub(super) fn spawn(
        &mut self,
        webview: Entity,
        delivery: ChatAttachmentDelivery,
        paths: Vec<PathBuf>,
    ) {
        if paths.is_empty() {
            return;
        }
        let requested = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let needs_video = matches!(delivery, ChatAttachmentDelivery::Hydrated)
            && paths.iter().any(|path| {
                vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
                    == Some(vmux_api::media::MediaKind::Video)
            });
        let video_server = if needs_video {
            if self.video_server.state.is_none() {
                match VideoServerStart(self.runtime.clone()).run() {
                    Ok((handle, task)) => {
                        self.video_server.state = Some(Ok(handle));
                        self.video_server.task = Some(task);
                    }
                    Err(error) => {
                        self.video_server.state = Some(Err(error.to_string()));
                    }
                }
            }
            self.video_server
                .state
                .as_ref()
                .and_then(|state| state.as_ref().ok())
                .cloned()
        } else {
            None
        };
        let wake = self
            .wake
            .as_deref()
            .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
        let job = ChatAttachmentJob {
            delivery,
            paths,
            video_server,
        };
        let task = IoTaskPool::get().spawn(async move {
            let result = job.run();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        self.commands.spawn(ChatAttachmentTask {
            webview,
            delivery,
            paths: requested,
            task,
        });
    }

    pub(super) fn selected(&mut self, webview: Entity, paths: Vec<PathBuf>) {
        self.spawn(webview, ChatAttachmentDelivery::Selected, paths);
    }
}

pub trait ChatAttachmentHydrating {
    fn state(&self) -> crate::event::ChatAttachments;

    fn hydrate_transcript(&self, state: &mut ChatTranscriptState) -> bool;

    fn hydrate_snapshot(&self, snapshot: &mut ChatSnapshot) -> bool;

    fn hydration_paths(
        &self,
        transcript: &ChatTranscriptState,
        snapshot: &ChatSnapshot,
    ) -> Vec<String>;
}

impl ChatAttachmentHydrating for ChatAttachmentProjection {
    fn state(&self) -> crate::event::ChatAttachments {
        crate::event::ChatAttachments {
            attachments: self.selected.clone(),
        }
    }

    fn hydrate_transcript(&self, state: &mut ChatTranscriptState) -> bool {
        let mut changed = false;
        for item in &mut state.items {
            let ChatItem::User {
                text, attachments, ..
            } = item
            else {
                continue;
            };
            let previous = attachments.len();
            vmux_api::prompt_media::PromptMediaPaths::append_videos(text, attachments);
            changed |= previous != attachments.len();
            for attachment in attachments {
                let Some(preview) = self.previews.get(&attachment.path) else {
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
        changed
    }

    fn hydrate_snapshot(&self, snapshot: &mut ChatSnapshot) -> bool {
        let mut changed = false;
        for prompt in &mut snapshot.queued {
            let previous = prompt.attachments.len();
            vmux_api::prompt_media::PromptMediaPaths::append_videos(
                &prompt.text,
                &mut prompt.attachments,
            );
            changed |= previous != prompt.attachments.len();
            for attachment in &mut prompt.attachments {
                let Some(preview) = self.previews.get(&attachment.path) else {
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
        changed
    }

    fn hydration_paths(
        &self,
        transcript: &ChatTranscriptState,
        snapshot: &ChatSnapshot,
    ) -> Vec<String> {
        let mut paths = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let groups = std::iter::once(self.selected.as_slice())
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
                    || self.resolved.contains(&attachment.path)
                    || self.pending.contains(&attachment.path)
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

impl ChatAttachmentTask {
    const THUMBNAIL_SOURCE_LIMIT: u64 = crate::MediaThumbnail::SOURCE_LIMIT;
    pub(crate) const THUMBNAIL_TOTAL_LIMIT: u64 = crate::MediaThumbnail::TOTAL_LIMIT;
    pub(super) const THUMBNAIL_MAX_EDGE: u32 = crate::MediaThumbnail::MAX_EDGE;
}

#[derive(Clone)]
struct ChatAttachmentJob {
    delivery: ChatAttachmentDelivery,
    paths: Vec<PathBuf>,
    video_server: Option<VideoServerHandle>,
}

impl Job for ChatAttachmentJob {
    type Output = AttachmentResult;

    fn run(self) -> Self::Output {
        let mut result = AttachmentResult::default();
        for path in self.paths {
            if matches!(self.delivery, ChatAttachmentDelivery::Hydrated)
                && vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
                    == Some(vmux_api::media::MediaKind::Video)
            {
                let local = VideoSource::path(&path.to_string_lossy());
                let Some(mut attachment) = Self::read_attachment(&local) else {
                    continue;
                };
                let Some(server) = self.video_server.as_ref() else {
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
            let attachment = match self.delivery {
                ChatAttachmentDelivery::Hydrated => Self::read_preview(&path),
                ChatAttachmentDelivery::Selected => Self::read_attachment(&path),
            };
            if let Some(attachment) = attachment {
                result.attachments.push(attachment);
            }
        }
        result
    }
}

impl ChatAttachmentJob {
    fn file_size(path: &Path) -> Option<u64> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        (!metadata.file_type().is_symlink() && metadata.file_type().is_file())
            .then_some(metadata.len())
    }

    fn read_attachment(path: &Path) -> Option<ChatAttachment> {
        let size = Self::file_size(path)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let mime_type = AttachmentMedia(path).mime();
        Some(ChatAttachment {
            path: path.to_string_lossy().into_owned(),
            name,
            mime_type,
            size,
            preview_data_url: String::new(),
            media_url: String::new(),
        })
    }

    fn read_preview(path: &Path) -> Option<ChatAttachment> {
        let mut attachment = Self::read_attachment(path)?;
        if !attachment.mime_type.starts_with("image/") {
            return None;
        }
        attachment.preview_data_url =
            AttachmentMedia(Path::new(&attachment.path)).thumbnail_data_url(attachment.size);
        (!attachment.preview_data_url.is_empty()).then_some(attachment)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AttachmentMedia<'a>(pub(crate) &'a Path);

impl AttachmentMedia<'_> {
    pub(crate) fn mime(self) -> String {
        vmux_api::media::MediaKind::attachment_mime(&self.0.to_string_lossy()).to_string()
    }

    pub(crate) fn thumbnail_data_url(self, source_size: u64) -> String {
        if source_size > ChatAttachmentTask::THUMBNAIL_SOURCE_LIMIT {
            return String::new();
        }
        crate::MediaThumbnail::read(
            self.0,
            ChatAttachmentTask::THUMBNAIL_SOURCE_LIMIT,
            ChatAttachmentTask::THUMBNAIL_MAX_EDGE,
        )
    }
}
