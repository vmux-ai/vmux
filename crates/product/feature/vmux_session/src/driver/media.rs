use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

use crate::event::{ChatMediaEntries, ChatMediaEntry};
use crate::host::media::hydration::ChatAttachmentTask;
use crate::platform::{Host, SessionPlatform};

pub(crate) struct MediaFsIo;

impl MediaFsIo {
    pub(crate) fn walk_composer_files(
        root: &Path,
        max_scan: usize,
    ) -> Vec<(PathBuf, String, bool)> {
        let mut results = Vec::new();
        let walk = WalkBuilder::new(root)
            .hidden(true)
            .parents(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .follow_links(false)
            .build();
        for entry in walk.take(max_scan) {
            let Ok(entry) = entry else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let Some(kind) = entry.file_type() else {
                continue;
            };
            let Ok(relative) = entry.path().strip_prefix(root) else {
                continue;
            };
            results.push((
                entry.path().to_path_buf(),
                relative.to_string_lossy().into_owned(),
                kind.is_dir(),
            ));
        }
        results
    }

    pub(crate) fn file_size(path: &Path) -> Option<u64> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        (!metadata.file_type().is_symlink() && metadata.file_type().is_file())
            .then_some(metadata.len())
    }

    pub(crate) fn chat_media_entries(request_id: u64, query: String) -> ChatMediaEntries {
        let Some((home, directory, filter)) = Self::resolve_media_directory(&query) else {
            return ChatMediaEntries {
                request_id,
                query,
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
                    crate::host::media::AttachmentMedia(&path).mime()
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
            request_id,
            query,
            entries,
        }
    }

    fn resolve_media_directory(query: &str) -> Option<(PathBuf, PathBuf, String)> {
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

    pub(crate) fn chat_media_previews(mut response: ChatMediaEntries) -> ChatMediaEntries {
        let mut remaining_thumbnail_bytes = ChatAttachmentTask::THUMBNAIL_TOTAL_LIMIT;
        for entry in &mut response.entries {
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
            entry.preview_data_url = crate::host::media::AttachmentMedia(Path::new(&entry.path))
                .thumbnail_data_url(source_size);
            if !entry.preview_data_url.is_empty() {
                remaining_thumbnail_bytes = remaining_thumbnail_bytes.saturating_sub(source_size);
            }
        }
        response
    }

    pub(crate) fn tiff_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Tiff).ok()?;
        let mut output = std::io::Cursor::new(Vec::new());
        image.write_to(&mut output, image::ImageFormat::Png).ok()?;
        Some(output.into_inner())
    }

    pub(crate) fn clipboard_image_path() -> Option<PathBuf> {
        if let Some(path) = vmux_ecs::clipboard::Clipboard::image_file_path() {
            return Some(PathBuf::from(path));
        }
        let png = vmux_ecs::clipboard::Clipboard::read_image_png().or_else(|| {
            vmux_ecs::clipboard::Clipboard::read_image_tiff()
                .and_then(|bytes| Self::tiff_to_png(&bytes))
        })?;
        let directory = Self::clipboard_image_dir()?;
        let path = directory.join(format!("clipboard-{}.png", uuid::Uuid::new_v4()));
        vmux_path::AtomicFile::write_private(&path, &png).ok()?;
        Some(path)
    }

    fn clipboard_image_dir() -> Option<PathBuf> {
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
        Some(directory)
    }
}
