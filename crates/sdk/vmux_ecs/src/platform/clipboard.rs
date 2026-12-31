#[cfg(any(target_os = "macos", target_os = "linux", test))]
use std::path::Path;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

#[derive(Clone, Copy)]
pub(super) struct ClipboardQuery(pub(super) ());

#[derive(Clone, Copy)]
pub(super) struct ClipboardTextWrite(pub(super) bool);

pub(super) struct ClipboardTextRead(pub(super) Option<String>);

#[derive(Clone, Copy)]
pub(super) struct ClipboardHtmlWrite(pub(super) bool);

pub(super) struct ClipboardHtmlRead(pub(super) Option<String>);

#[derive(Clone, Copy)]
pub(super) struct ClipboardHasImage(pub(super) bool);

pub(super) struct ClipboardImagePng(pub(super) Option<Vec<u8>>);

#[cfg(target_os = "macos")]
pub(super) struct ClipboardImageTiff(pub(super) Option<Vec<u8>>);

pub(super) struct ClipboardImageFilePath(pub(super) Option<String>);

pub enum Clipboard {}

impl Clipboard {
    pub fn write(text: String) {
        if text.is_empty() {
            return;
        }
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                let _ = Self::write_blocking(&text);
            })
            .detach();
    }

    pub fn write_blocking(text: &str) -> bool {
        ClipboardTextWrite::from(text).0
    }

    pub fn read_text() -> Option<String> {
        ClipboardTextRead::from(ClipboardQuery(())).0
    }

    pub fn write_html_blocking(html: &str) -> bool {
        ClipboardHtmlWrite::from(html).0
    }

    pub fn read_html() -> Option<String> {
        ClipboardHtmlRead::from(ClipboardQuery(())).0
    }

    pub fn has_image() -> bool {
        ClipboardHasImage::from(ClipboardQuery(())).0
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        ClipboardImagePng::from(ClipboardQuery(())).0
    }

    pub fn read_image_tiff() -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        {
            ClipboardImageTiff::from(ClipboardQuery(())).0
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    pub fn image_file_path() -> Option<String> {
        ClipboardImageFilePath::from(ClipboardQuery(())).0
    }

    #[cfg(any(target_os = "macos", target_os = "linux", test))]
    pub(crate) fn is_image_path(path: &Path) -> bool {
        const IMAGE_EXTS: &[&str] = &[
            "png", "jpg", "jpeg", "gif", "webp", "tiff", "tif", "bmp", "heic",
        ];
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        IMAGE_EXTS.iter().any(|k| ext.eq_ignore_ascii_case(k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_extensions_detected_case_insensitively() {
        assert!(Clipboard::is_image_path(Path::new("/tmp/Screenshot.png")));
        assert!(Clipboard::is_image_path(Path::new("/tmp/a.JPG")));
        assert!(Clipboard::is_image_path(Path::new("/tmp/a.jpeg")));
        assert!(!Clipboard::is_image_path(Path::new("/tmp/notes.txt")));
        assert!(!Clipboard::is_image_path(Path::new("/tmp/noext")));
    }
}
