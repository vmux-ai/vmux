use std::path::{Path, PathBuf};

use base64::Engine;
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};

use super::super::session::ChatAttachmentProjection;
use crate::event::{ChatAttachment, ChatItem, ChatSnapshot, ChatTranscriptState};

#[derive(Component)]
pub(super) struct ChatAttachmentTask {
    pub(super) webview: Entity,
    pub(super) delivery: ChatAttachmentDelivery,
    pub(super) paths: Vec<String>,
    pub(super) task: Task<AttachmentResult>,
}

#[derive(Default)]
pub(super) struct AttachmentResult {
    pub(super) attachments: Vec<ChatAttachment>,
    pub(super) videos: std::collections::HashMap<String, crate::driver::video::Source>,
}

#[derive(Clone, Copy)]
pub(super) enum ChatAttachmentDelivery {
    Selected,
    Hydrated,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct AttachmentTasks<'w, 's> {
    proxy: Option<Res<'w, bevy::winit::EventLoopProxyWrapper>>,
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
        let wake = vmux_runner::WinitWake::beside(self.proxy.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let _wake = wake;
            let mut result = AttachmentResult::default();
            for path in paths {
                if matches!(delivery, ChatAttachmentDelivery::Hydrated)
                    && vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
                        == Some(vmux_api::media::MediaKind::Video)
                {
                    let local = crate::driver::video::Source::path(&path.to_string_lossy());
                    let Some(mut attachment) = ChatAttachmentTask::attachment(local.clone()) else {
                        continue;
                    };
                    let Ok(source) = crate::driver::video::Source::open(&local) else {
                        continue;
                    };
                    attachment.path = path.to_string_lossy().into_owned();
                    attachment.media_url = source.url();
                    result.videos.insert(attachment.path.clone(), source);
                    result.attachments.push(attachment);
                    continue;
                }
                let attachment = match delivery {
                    ChatAttachmentDelivery::Hydrated => ChatAttachmentTask::preview(path),
                    ChatAttachmentDelivery::Selected => ChatAttachmentTask::attachment(path),
                };
                if let Some(attachment) = attachment {
                    result.attachments.push(attachment);
                }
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

impl ChatAttachmentProjection {
    pub fn hydrate_transcript(&self, state: &mut ChatTranscriptState) -> bool {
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
            changed |= self.hydrate(attachments);
        }
        changed
    }

    pub fn hydrate_snapshot(&self, snapshot: &mut ChatSnapshot) -> bool {
        let mut changed = false;
        for prompt in &mut snapshot.queued {
            let previous = prompt.attachments.len();
            vmux_api::prompt_media::PromptMediaPaths::append_videos(
                &prompt.text,
                &mut prompt.attachments,
            );
            changed |= previous != prompt.attachments.len();
            changed |= self.hydrate(&mut prompt.attachments);
        }
        changed
    }

    pub fn hydration_paths(
        &self,
        transcript: &ChatTranscriptState,
        snapshot: &ChatSnapshot,
    ) -> Vec<String> {
        let mut paths = Vec::new();
        let mut seen = std::collections::HashSet::new();
        self.append_hydration_paths(&self.selected, &mut paths, &mut seen);
        for item in &transcript.items {
            let ChatItem::User { attachments, .. } = item else {
                continue;
            };
            self.append_hydration_paths(attachments, &mut paths, &mut seen);
        }
        for prompt in &snapshot.queued {
            self.append_hydration_paths(&prompt.attachments, &mut paths, &mut seen);
        }
        paths
    }

    fn hydrate(&self, attachments: &mut [ChatAttachment]) -> bool {
        let mut changed = false;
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
        changed
    }

    fn append_hydration_paths(
        &self,
        attachments: &[ChatAttachment],
        paths: &mut Vec<String>,
        seen: &mut std::collections::HashSet<String>,
    ) {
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
}

impl ChatAttachmentTask {
    const THUMBNAIL_SOURCE_LIMIT: u64 = 25 * 1024 * 1024;
    pub(super) const THUMBNAIL_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
    pub(super) const THUMBNAIL_MAX_EDGE: u32 = 512;

    pub(super) fn mime(path: &Path) -> String {
        let path_str = path.to_string_lossy();
        if let Some(mime) = vmux_api::media::MediaKind::mime(&path_str) {
            return mime.to_string();
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "tif" | "tiff" => "image/tiff",
            "heic" | "heif" => "image/heic",
            "json" => "application/json",
            "csv" => "text/csv",
            "html" | "htm" => "text/html",
            "md" | "markdown" => "text/markdown",
            "txt" | "rs" | "toml" | "ron" | "yaml" | "yml" | "js" | "ts" | "tsx" | "jsx"
            | "css" | "sh" | "zsh" | "bash" | "py" | "go" | "c" | "h" | "cc" | "cpp" | "hpp"
            | "java" | "kt" | "swift" => "text/plain",
            "zip" => "application/zip",
            "gz" => "application/gzip",
            "tar" => "application/x-tar",
            _ => "application/octet-stream",
        }
        .to_string()
    }

    fn attachment(path: PathBuf) -> Option<ChatAttachment> {
        let size = crate::driver::media::MediaFsIo::file_size(&path)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let mime_type = Self::mime(&path);
        Some(ChatAttachment {
            path: path.to_string_lossy().into_owned(),
            name,
            mime_type,
            size,
            preview_data_url: String::new(),
            media_url: String::new(),
        })
    }

    pub(super) fn thumbnail_data_url(path: &Path, source_size: u64) -> String {
        if source_size > Self::THUMBNAIL_SOURCE_LIMIT {
            return String::new();
        }
        let Some(mime) = vmux_api::media::MediaKind::image_mime(&path.to_string_lossy()) else {
            return String::new();
        };
        if mime == "image/svg+xml" || mime == "image/avif" {
            return String::new();
        }
        let Some(bytes) = crate::driver::media::MediaFsIo::read_bytes(path) else {
            return String::new();
        };
        let Ok(image) = image::load_from_memory(&bytes) else {
            return String::new();
        };
        let thumbnail = image.thumbnail(Self::THUMBNAIL_MAX_EDGE, Self::THUMBNAIL_MAX_EDGE);
        let mut output = std::io::Cursor::new(Vec::new());
        if thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .is_err()
        {
            return String::new();
        }
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(output.into_inner())
        )
    }

    fn preview(path: PathBuf) -> Option<ChatAttachment> {
        let mut attachment = Self::attachment(path)?;
        if !attachment.mime_type.starts_with("image/") {
            return None;
        }
        attachment.preview_data_url =
            Self::thumbnail_data_url(Path::new(&attachment.path), attachment.size);
        (!attachment.preview_data_url.is_empty()).then_some(attachment)
    }
}
