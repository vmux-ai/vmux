use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypePNG,
    NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use tracing::warn;

use super::{
    Clipboard, ClipboardHasImage, ClipboardHtmlRead, ClipboardHtmlWrite, ClipboardImageFilePath,
    ClipboardImagePng, ClipboardImageTiff, ClipboardQuery, ClipboardTextRead, ClipboardTextWrite,
};

impl From<&str> for ClipboardTextWrite {
    fn from(text: &str) -> Self {
        let written = match Command::new("/usr/bin/pbcopy")
            .stdin(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(stdin) = child.stdin.as_mut()
                    && stdin.write_all(text.as_bytes()).is_err()
                {
                    let _ = child.wait();
                    return Self(false);
                }
                child.wait().is_ok_and(|status| status.success())
            }
            Err(e) => {
                warn!("pbcopy failed: {e}");
                false
            }
        };
        Self(written)
    }
}

impl From<ClipboardQuery> for ClipboardTextRead {
    fn from(_: ClipboardQuery) -> Self {
        let Ok(output) = Command::new("/usr/bin/pbpaste").output() else {
            return Self(None);
        };
        if !output.status.success() {
            return Self(None);
        }
        Self(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
    }
}

impl From<&str> for ClipboardHtmlWrite {
    fn from(html: &str) -> Self {
        let html_type = unsafe { NSPasteboardTypeHTML };
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let value = NSString::from_str(html);
        Self(pasteboard.setString_forType(&value, html_type))
    }
}

impl From<ClipboardQuery> for ClipboardHtmlRead {
    fn from(_: ClipboardQuery) -> Self {
        let html_type = unsafe { NSPasteboardTypeHTML };
        let text = NSPasteboard::generalPasteboard()
            .stringForType(html_type)
            .map(|value| value.to_string());
        Self(text)
    }
}

impl From<ClipboardQuery> for ClipboardHasImage {
    fn from(_: ClipboardQuery) -> Self {
        let image_types =
            unsafe { NSArray::from_slice(&[NSPasteboardTypePNG, NSPasteboardTypeTIFF]) };
        Self(
            NSPasteboard::generalPasteboard()
                .availableTypeFromArray(&image_types)
                .is_some(),
        )
    }
}

impl From<ClipboardQuery> for ClipboardImagePng {
    fn from(_: ClipboardQuery) -> Self {
        let png_type = unsafe { NSPasteboardTypePNG };
        let data = NSPasteboard::generalPasteboard()
            .dataForType(png_type)
            .map(|bytes| bytes.to_vec());
        Self(data)
    }
}

impl From<ClipboardQuery> for ClipboardImageTiff {
    fn from(_: ClipboardQuery) -> Self {
        let tiff_type = unsafe { NSPasteboardTypeTIFF };
        let data = NSPasteboard::generalPasteboard()
            .dataForType(tiff_type)
            .map(|bytes| bytes.to_vec());
        Self(data)
    }
}

impl From<ClipboardQuery> for ClipboardImageFilePath {
    fn from(_: ClipboardQuery) -> Self {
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
            if Clipboard::is_image_path(&path) {
                return Self(Some(path.to_string_lossy().into_owned()));
            }
        }
        Self(None)
    }
}
