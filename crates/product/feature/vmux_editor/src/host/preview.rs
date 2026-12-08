use std::path::Path;

use base64::Engine;
use vmux_ecs::event::{FileLine, PreviewKind};

use crate::host::highlight::{Highlighter, LoadError};

pub(crate) struct PreviewBuilder;

impl PreviewBuilder {
    const TEXT_PREVIEW_LINES: usize = 200;
    pub(crate) const IMAGE_BYTES_CAP: u64 = 25 * 1024 * 1024;
    pub(crate) const THUMB_MAX_EDGE: u32 = 64;

    pub(crate) fn is_image(path: &Path) -> bool {
        Self::image_mime(path).is_some()
    }

    pub(crate) fn thumbnail(bytes: &[u8], max_edge: u32) -> Result<Vec<u8>, String> {
        let image = image::load_from_memory(bytes).map_err(|error| error.to_string())?;
        let thumbnail = image.thumbnail(max_edge, max_edge);
        let mut output = std::io::Cursor::new(Vec::new());
        thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(output.into_inner())
    }

    pub(crate) fn build(path: &Path, dark: bool) -> PreviewKind {
        Self::build_with_cap(path, Self::IMAGE_BYTES_CAP, dark)
    }

    fn build_with_cap(path: &Path, cap: u64, dark: bool) -> PreviewKind {
        if path.is_dir() {
            return PreviewKind::Dir(crate::host::directory::DirectoryPath(path).read());
        }
        let metadata = match crate::driver::fs::EditorFsIo::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => return PreviewKind::Error(error.to_string()),
        };
        if !metadata.file_type().is_file() {
            return Self::info(&metadata, "file");
        }
        if let Some(mime) = Self::image_mime(path) {
            if metadata.len() > cap {
                return Self::info(&metadata, "image (too large to preview)");
            }
            return match crate::driver::fs::EditorFsIo::read_bounded_regular(path, cap) {
                Ok(Some(bytes)) => PreviewKind::Image {
                    url: Self::image_url(mime, &bytes),
                },
                Ok(None) => Self::info(&metadata, "image (too large to preview)"),
                Err(error) => PreviewKind::Error(error.to_string()),
            };
        }
        if vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
            == Some(vmux_api::media::MediaKind::Video)
        {
            let path_string = path.to_string_lossy();
            return PreviewKind::Video {
                url: Self::raw_url(path),
                path: path_string.clone().into_owned(),
                native: cfg!(target_os = "macos")
                    && vmux_api::media::MediaKind::requires_native_video(&path_string),
            };
        }
        match Highlighter::load_file(path, dark) {
            Ok(output) => {
                let lines: Vec<FileLine> = output
                    .lines
                    .into_iter()
                    .take(Self::TEXT_PREVIEW_LINES)
                    .collect();
                PreviewKind::Text(lines)
            }
            Err(LoadError::Binary) => Self::info(&metadata, "binary"),
            Err(LoadError::Unreadable(_)) => Self::info(&metadata, "file"),
        }
    }

    fn image_mime(path: &Path) -> Option<&'static str> {
        vmux_api::media::MediaKind::image_mime(&path.to_string_lossy())
    }

    pub(crate) fn image_url(mime: &str, bytes: &[u8]) -> String {
        format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    fn raw_url(path: &Path) -> String {
        url::Url::from_file_path(path)
            .map(|url| format!("{url}?vmux-raw=1"))
            .unwrap_or_default()
    }

    fn info(metadata: &std::fs::Metadata, kind: &str) -> PreviewKind {
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs().to_string())
            .unwrap_or_default();
        PreviewKind::Info {
            size: metadata.len(),
            modified,
            kind: kind.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl PreviewBuilder {
        fn png_bytes(w: u32, h: u32) -> Vec<u8> {
            let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        }
    }

    #[test]
    fn downscale_caps_longest_edge_and_is_valid_png() {
        let src = PreviewBuilder::png_bytes(200, 100);
        let thumb = PreviewBuilder::thumbnail(&src, 64).unwrap();
        let decoded = image::load_from_memory(&thumb).unwrap();
        assert!(decoded.width() <= 64 && decoded.height() <= 64);
        assert_eq!(decoded.width().max(decoded.height()), 64);
    }

    #[test]
    fn downscale_rejects_garbage() {
        assert!(PreviewBuilder::thumbnail(&[0, 1, 2, 3], 64).is_err());
    }

    #[test]
    fn build_preview_dir_text_image_info() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("sub");
        std::fs::create_dir(&d).unwrap();
        assert!(matches!(
            PreviewBuilder::build(&d, true),
            PreviewKind::Dir(_)
        ));

        let t = tmp.path().join("a.rs");
        std::fs::write(&t, "fn main() {}\n").unwrap();
        assert!(matches!(
            PreviewBuilder::build(&t, true),
            PreviewKind::Text(_)
        ));

        let p = tmp.path().join("p.png");
        std::fs::write(&p, PreviewBuilder::png_bytes(8, 8)).unwrap();
        assert!(matches!(
            PreviewBuilder::build(&p, true),
            PreviewKind::Image { .. }
        ));

        let b = tmp.path().join("blob.bin");
        std::fs::write(&b, [0u8; 4]).unwrap();
        assert!(matches!(
            PreviewBuilder::build(&b, true),
            PreviewKind::Info { .. }
        ));
    }

    #[test]
    fn build_preview_image_over_cap_is_info() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("huge.png");
        std::fs::write(&p, PreviewBuilder::png_bytes(8, 8)).unwrap();
        let k = PreviewBuilder::build_with_cap(&p, 1, true);
        assert!(matches!(k, PreviewKind::Info { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn build_preview_rejects_fifo_image_without_blocking() {
        let tmp = tempfile::tempdir().unwrap();
        let fifo = tmp.path().join("pipe.png");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let preview = PreviewBuilder::build(&fifo, true);
        assert!(matches!(preview, PreviewKind::Info { .. }));
    }
}
