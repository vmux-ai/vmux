use crate::platform::clipboard::{ClipboardPlatform, Host};

pub struct Clipboard;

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
