use std::path::{Path, PathBuf};

use vmux_job::Job;

use super::hydration::{AttachmentMedia, ChatAttachmentTask};
use crate::event::{ChatMediaEntries, ChatMediaEntry};
use crate::platform::{Host, SessionPlatform};

#[derive(Clone)]
pub(super) struct ChatMediaListJob {
    pub(super) request_id: u64,
    pub(super) query: String,
}

impl Job for ChatMediaListJob {
    type Output = ChatMediaEntries;

    fn run(self) -> Self::Output {
        let Some((home, directory, filter)) = self.resolve_directory() else {
            return ChatMediaEntries {
                request_id: self.request_id,
                query: self.query,
                entries: Vec::new(),
            };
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
        ChatMediaEntries {
            request_id: self.request_id,
            query: self.query,
            entries,
        }
    }
}

impl ChatMediaListJob {
    fn resolve_directory(&self) -> Option<(PathBuf, PathBuf, String)> {
        let query = self.query.as_str();
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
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
        let home = home.canonicalize().ok()?;
        let directory = directory.canonicalize().ok()?;
        directory
            .starts_with(&home)
            .then_some((home, directory, filter))
    }
}

#[derive(Clone)]
pub(super) struct ChatMediaPreviewJob(pub(super) ChatMediaEntries);

impl Job for ChatMediaPreviewJob {
    type Output = ChatMediaEntries;

    fn run(mut self) -> Self::Output {
        let mut remaining_thumbnail_bytes = ChatAttachmentTask::THUMBNAIL_TOTAL_LIMIT;
        for entry in &mut self.0.entries {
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
                remaining_thumbnail_bytes = remaining_thumbnail_bytes.saturating_sub(source_size);
            }
        }
        self.0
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

#[derive(Clone)]
pub(super) struct ClipboardImageJob;

impl Job for ClipboardImageJob {
    type Output = Option<PathBuf>;

    fn run(self) -> Self::Output {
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
    }
}
