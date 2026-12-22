use tracing::warn;

use super::ClipboardPlatform;

pub(crate) struct Host;

impl ClipboardPlatform for Host {
    fn write_blocking(_text: &str) -> bool {
        warn!("clipboard write not implemented on this platform");
        false
    }

    fn read_text() -> Option<String> {
        None
    }

    fn write_html_blocking(_html: &str) -> bool {
        warn!("clipboard html write not implemented on this platform");
        false
    }

    fn read_html() -> Option<String> {
        None
    }

    fn has_image() -> bool {
        false
    }

    fn read_image_png() -> Option<Vec<u8>> {
        None
    }

    fn read_image_tiff() -> Option<Vec<u8>> {
        None
    }

    fn image_file_path() -> Option<String> {
        None
    }
}
