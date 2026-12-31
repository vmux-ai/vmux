use std::fs::Metadata;
use std::io::Cursor;
use std::path::Path;
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use vmux_api::media::{MediaKind, TypedMediaPath};
use vmux_contract::event::PreviewKind;

use crate::host::directory::DirectoryPath;
use crate::host::highlight::{HighlightedFile, LoadError};
use crate::platform::{BoundedRegularFile, FileMetadata, NativeVideoSupport};

pub(crate) struct PreviewSource<'a> {
    pub(crate) path: &'a Path,
    pub(crate) cap: u64,
    pub(crate) dark: bool,
}

impl PreviewSource<'_> {
    const TEXT_PREVIEW_LINES: usize = 200;
}

impl From<PreviewSource<'_>> for PreviewKind {
    fn from(source: PreviewSource<'_>) -> Self {
        let info = |metadata: &Metadata, kind: &str| {
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs().to_string())
                .unwrap_or_default();
            Self::Info {
                size: metadata.len(),
                modified,
                kind: kind.to_string(),
            }
        };
        let path = source.path;
        if path.is_dir() {
            return Self::Dir(Vec::try_from(DirectoryPath(path)).unwrap_or_default());
        }
        let metadata = match FileMetadata::try_from(path).map(|meta| meta.0) {
            Ok(metadata) => metadata,
            Err(error) => return Self::Error(error.to_string()),
        };
        if !metadata.file_type().is_file() {
            return info(&metadata, "file");
        }
        if let Some(mime) =
            Option::<&str>::from(TypedMediaPath(MediaKind::Image, &path.to_string_lossy()))
        {
            return match BoundedRegularFile::try_from((path, source.cap)).map(|file| file.0) {
                Ok(Some(bytes)) => Self::Image {
                    url: format!("data:{mime};base64,{}", STANDARD.encode(&bytes)),
                },
                Ok(None) => info(&metadata, "image (too large to preview)"),
                Err(error) => Self::Error(error.to_string()),
            };
        }
        if MediaKind::try_from(path.to_string_lossy().as_ref()).ok() == Some(MediaKind::Video) {
            let path_string = path.to_string_lossy();
            let url = url::Url::from_file_path(path)
                .map(|url| format!("{url}?vmux-raw=1"))
                .unwrap_or_default();
            return Self::Video {
                url,
                path: path_string.clone().into_owned(),
                native: NativeVideoSupport::from(path_string.as_ref()).0,
            };
        }
        match HighlightedFile::try_from((path, source.dark)) {
            Ok(output) => Self::Text(
                output
                    .lines
                    .into_iter()
                    .take(PreviewSource::TEXT_PREVIEW_LINES)
                    .collect(),
            ),
            Err(LoadError::Binary) => info(&metadata, "binary"),
            Err(LoadError::Unreadable(_)) => info(&metadata, "file"),
        }
    }
}

pub(crate) struct PreviewImage<'a>(pub(crate) &'a [u8]);

impl PreviewImage<'_> {
    pub(crate) const BYTES_CAP: u64 = 25 * 1024 * 1024;
    pub(crate) const THUMB_MAX_EDGE: u32 = 64;
}

impl TryFrom<PreviewImage<'_>> for Vec<u8> {
    type Error = String;

    fn try_from(image: PreviewImage<'_>) -> Result<Self, String> {
        let image = image::load_from_memory(image.0).map_err(|error| error.to_string())?;
        let thumbnail = image.thumbnail(PreviewImage::THUMB_MAX_EDGE, PreviewImage::THUMB_MAX_EDGE);
        let mut output = Cursor::new(Vec::new());
        thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        Ok(output.into_inner())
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
        let thumb = Vec::try_from(PreviewImage(&src)).unwrap();
        let decoded = image::load_from_memory(&thumb).unwrap();
        assert!(decoded.width() <= 64 && decoded.height() <= 64);
        assert_eq!(decoded.width().max(decoded.height()), 64);
    }

    #[test]
    fn downscale_rejects_garbage() {
        assert!(Vec::try_from(PreviewImage(&[0, 1, 2, 3])).is_err());
    }

    #[test]
    fn build_preview_dir_text_image_info() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let d = tmp.path().join("sub");
        fs::create_dir(&d).unwrap();
        assert!(matches!(
            PreviewKind::from(PreviewSource {
                path: &d,
                cap: PreviewImage::BYTES_CAP,
                dark: true,
            }),
            PreviewKind::Dir(_)
        ));

        let t = tmp.path().join("a.rs");
        fs::write(&t, "fn main() {}\n").unwrap();
        assert!(matches!(
            PreviewKind::from(PreviewSource {
                path: &t,
                cap: PreviewImage::BYTES_CAP,
                dark: true,
            }),
            PreviewKind::Text(_)
        ));

        let p = tmp.path().join("p.png");
        fs::write(&p, png_bytes(8, 8)).unwrap();
        assert!(matches!(
            PreviewKind::from(PreviewSource {
                path: &p,
                cap: PreviewImage::BYTES_CAP,
                dark: true,
            }),
            PreviewKind::Image { .. }
        ));

        let b = tmp.path().join("blob.bin");
        fs::write(&b, [0u8; 4]).unwrap();
        assert!(matches!(
            PreviewKind::from(PreviewSource {
                path: &b,
                cap: PreviewImage::BYTES_CAP,
                dark: true,
            }),
            PreviewKind::Info { .. }
        ));
    }

    #[test]
    fn build_preview_image_over_cap_is_info() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let p = tmp.path().join("huge.png");
        fs::write(&p, png_bytes(8, 8)).unwrap();
        let k = PreviewKind::from(PreviewSource {
            path: &p,
            cap: 1,
            dark: true,
        });
        assert!(matches!(k, PreviewKind::Info { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn build_preview_rejects_fifo_image_without_blocking() {
        let tmp = vmux_test::TempDir::new("vmux-ed-src-host-preview").unwrap();
        let fifo = tmp.path().join("pipe.png");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let preview = PreviewKind::from(PreviewSource {
            path: &fifo,
            cap: PreviewImage::BYTES_CAP,
            dark: true,
        });
        assert!(matches!(preview, PreviewKind::Info { .. }));
    }
}
