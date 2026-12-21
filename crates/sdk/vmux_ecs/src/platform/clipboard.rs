use std::path::Path;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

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
        Host::write_blocking(text)
    }

    pub fn read_text() -> Option<String> {
        Host::read_text()
    }

    pub fn has_image() -> bool {
        Host::has_image()
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        Host::read_image_png()
    }

    pub fn read_image_tiff() -> Option<Vec<u8>> {
        Host::read_image_tiff()
    }

    pub fn image_file_path() -> Option<String> {
        Host::image_file_path()
    }
}

pub(crate) trait ClipboardPlatform {
    fn write_blocking(text: &str) -> bool;

    fn read_text() -> Option<String>;

    fn has_image() -> bool;

    fn read_image_png() -> Option<Vec<u8>>;

    fn read_image_tiff() -> Option<Vec<u8>>;

    fn image_file_path() -> Option<String>;

    #[allow(dead_code)]
    fn is_image_path(path: &Path) -> bool {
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
        assert!(Host::is_image_path(Path::new("/tmp/Screenshot.png")));
        assert!(Host::is_image_path(Path::new("/tmp/a.JPG")));
        assert!(Host::is_image_path(Path::new("/tmp/a.jpeg")));
        assert!(!Host::is_image_path(Path::new("/tmp/notes.txt")));
        assert!(!Host::is_image_path(Path::new("/tmp/noext")));
    }
}
