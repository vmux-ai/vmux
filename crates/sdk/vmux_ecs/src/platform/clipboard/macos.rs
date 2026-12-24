use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypePNG,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use tracing::warn;

use super::ClipboardPlatform;

pub(crate) struct Host;

impl ClipboardPlatform for Host {
    fn write_blocking(text: &str) -> bool {
        match Command::new("/usr/bin/pbcopy")
            .stdin(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(stdin) = child.stdin.as_mut()
                    && stdin.write_all(text.as_bytes()).is_err()
                {
                    let _ = child.wait();
                    return false;
                }
                child.wait().is_ok_and(|status| status.success())
            }
            Err(e) => {
                warn!("pbcopy failed: {e}");
                false
            }
        }
    }

    fn read_text() -> Option<String> {
        let output = Command::new("/usr/bin/pbpaste").output().ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn write_html_blocking(html: &str) -> bool {
        let html_type = unsafe { NSPasteboardTypeHTML };
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let value = NSString::from_str(html);
        pasteboard.setString_forType(&value, html_type)
    }

    fn read_html() -> Option<String> {
        let html_type = unsafe { NSPasteboardTypeHTML };
        let text = NSPasteboard::generalPasteboard().stringForType(html_type)?;
        Some(text.to_string())
    }

    fn has_image() -> bool {
        let image_types =
            unsafe { NSArray::from_slice(&[NSPasteboardTypePNG, NSPasteboardTypeTIFF]) };
        NSPasteboard::generalPasteboard()
            .availableTypeFromArray(&image_types)
            .is_some()
    }

    fn read_image_png() -> Option<Vec<u8>> {
        let png_type = unsafe { NSPasteboardTypePNG };
        let data = NSPasteboard::generalPasteboard().dataForType(png_type)?;
        Some(data.to_vec())
    }

    fn read_image_tiff() -> Option<Vec<u8>> {
        let tiff_type = unsafe { NSPasteboardTypeTIFF };
        let data = NSPasteboard::generalPasteboard().dataForType(tiff_type)?;
        Some(data.to_vec())
    }

    fn image_file_path() -> Option<String> {
        let url_type = unsafe { NSPasteboardTypeFileURL };
        let pasteboard = NSPasteboard::generalPasteboard();
        let mut candidates = Vec::new();
        if let Some(text) = pasteboard.stringForType(url_type) {
            candidates.push(text);
        }
        if let Some(items) = pasteboard.pasteboardItems() {
            for index in 0..items.count() {
                if let Some(text) = items.objectAtIndex(index).stringForType(url_type) {
                    candidates.push(text);
                }
            }
        }
        for candidate in candidates {
            let Some(url) = NSURL::URLWithString(&candidate) else {
                continue;
            };
            let resolved = url.filePathURL().unwrap_or(url);
            let Some(path) = resolved.path() else {
                continue;
            };
            let path = PathBuf::from(path.to_string());
            if super::Clipboard::is_image_path(&path) {
                return Some(path.to_string_lossy().into_owned());
            }
        }
        None
    }
}
