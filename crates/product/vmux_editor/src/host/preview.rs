use std::fs::Metadata;
use std::io::Cursor;
use std::path::Path;
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use vmux_api::media::MediaKind;
use vmux_contract::event::PreviewKind;

use crate::host::directory::DirectoryPath;
use crate::host::highlight::{HighlightedFile, LoadError};
use crate::platform::{BoundedRegularFile, FileMetadata, NativeVideoSupport};

pub(crate) struct PreviewSource<'a>(pub(crate) &'a Path);

impl PreviewSource<'_> {
    const TEXT_PREVIEW_LINES: usize = 200;

    pub(crate) fn is_image(&self) -> bool {
        MediaKind::image_mime(&self.0.to_string_lossy()).is_some()
    }

    pub(crate) fn build(&self, dark: bool) -> PreviewKind {
        self.build_with_cap(PreviewImage::BYTES_CAP, dark)
    }

    fn build_with_cap(&self, cap: u64, dark: bool) -> PreviewKind {
        let path = self.0;
        if path.is_dir() {
            return PreviewKind::Dir(DirectoryPath(path).read());
        }
        let metadata = match FileMetadata::try_from(path).map(|meta| meta.0) {
            Ok(metadata) => metadata,
            Err(error) => return PreviewKind::Error(error.to_string()),
        };
        if !metadata.file_type().is_file() {
            return Self::info(&metadata, "file");
        }
        if let Some(mime) = MediaKind::image_mime(&path.to_string_lossy()) {
            return match BoundedRegularFile::try_from((path, cap)).map(|file| file.0) {
                Ok(Some(bytes)) => PreviewKind::Image {
                    url: PreviewImage(&bytes).data_url(mime),
                },
                Ok(None) => Self::info(&metadata, "image (too large to preview)"),
                Err(error) => PreviewKind::Error(error.to_string()),
            };
        }
        if MediaKind::from_path(&path.to_string_lossy()) == Some(MediaKind::Video) {
            let path_string = path.to_string_lossy();
            let url = url::Url::from_file_path(path)
                .map(|url| format!("{url}?vmux-raw=1"))
                .unwrap_or_default();
            return PreviewKind::Video {
                url,
                path: path_string.clone().into_owned(),
                native: NativeVideoSupport::from(path_string.as_ref()).0,
            };
        }
        match HighlightedFile::try_from((path, dark)) {
            Ok(output) => PreviewKind::Text(
                output
                    .lines
                    .into_iter()
                    .take(Self::TEXT_PREVIEW_LINES)
                    .collect(),
            ),
            Err(LoadError::Binary) => Self::info(&metadata, "binary"),
            Err(LoadError::Unreadable(_)) => Self::info(&metadata, "file"),
        }
    }

    fn info(metadata: &Metadata, kind: &str) -> PreviewKind {
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs().to_string())
            .unwrap_or_default();
        PreviewKind::Info {
            size: metadata.len(),
            modified,
            kind: kind.to_string(),
        }
    }
}

pub(crate) struct PreviewImage<'a>(pub(crate) &'a [u8]);

impl PreviewImage<'_> {
    pub(crate) const BYTES_CAP: u64 = 25 * 1024 * 1024;
    pub(crate) const THUMB_MAX_EDGE: u32 = 64;

    pub(crate) fn thumbnail(&self, max_edge: u32) -> Result<Vec<u8>, String> {
        let image = image::load_from_memory(self.0).map_err(|error| error.to_string())?;
        let thumbnail = image.thumbnail(max_edge, max_edge);
        let mut output = Cursor::new(Vec::new());
        thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(output.into_inner())
    }

    pub(crate) fn data_url(&self, mime: &str) -> String {
        let encoded = STANDARD.encode(self.0);
        format!("data:{mime};base64,{encoded}")
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::fs;

    use super::*;

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn downscale_caps_longest_edge_and_is_valid_png() {
        let src = png_bytes(200, 100);
        let thumb = PreviewImage(&src).thumbnail(64).unwrap();
        let decoded = image::load_from_memory(&thumb).unwrap();
        assert!(decoded.width() <= 64 && decoded.height() <= 64);
        assert_eq!(decoded.width().max(decoded.height()), 64);
    }

    #[test]
    fn downscale_rejects_garbage() {
        assert!(PreviewImage(&[0, 1, 2, 3]).thumbnail(64).is_err());
    }

    #[test]
    fn build_preview_dir_text_image_info() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let d = tmp.path().join("sub");
        fs::create_dir(&d).unwrap();
        assert!(matches!(PreviewSource(&d).build(true), PreviewKind::Dir(_)));

        let t = tmp.path().join("a.rs");
        fs::write(&t, "fn main() {}\n").unwrap();
        assert!(matches!(
            PreviewSource(&t).build(true),
            PreviewKind::Text(_)
        ));

        let p = tmp.path().join("p.png");
        fs::write(&p, png_bytes(8, 8)).unwrap();
        assert!(matches!(
            PreviewSource(&p).build(true),
            PreviewKind::Image { .. }
        ));

        let b = tmp.path().join("blob.bin");
        fs::write(&b, [0u8; 4]).unwrap();
        assert!(matches!(
            PreviewSource(&b).build(true),
            PreviewKind::Info { .. }
        ));
    }

    #[test]
    fn build_preview_image_over_cap_is_info() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let p = tmp.path().join("huge.png");
        fs::write(&p, png_bytes(8, 8)).unwrap();
        let k = PreviewSource(&p).build_with_cap(1, true);
        assert!(matches!(k, PreviewKind::Info { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn build_preview_rejects_fifo_image_without_blocking() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let fifo = tmp.path().join("pipe.png");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let preview = PreviewSource(&fifo).build(true);
        assert!(matches!(preview, PreviewKind::Info { .. }));
    }
}
