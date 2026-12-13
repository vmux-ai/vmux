use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSURL};
use std::io::Write;
use std::process::{Command, Stdio};
use tracing::warn;

const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "tiff", "tif", "bmp", "heic",
];

impl super::Clipboard {
    pub fn write_blocking(text: &str) -> bool {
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

    pub fn read_text() -> Option<String> {
        let output = Command::new("/usr/bin/pbpaste").output().ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub fn has_image() -> bool {
        let image_types =
            unsafe { NSArray::from_slice(&[NSPasteboardTypePNG, NSPasteboardTypeTIFF]) };
        NSPasteboard::generalPasteboard()
            .availableTypeFromArray(&image_types)
            .is_some()
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        let png_type = unsafe { NSPasteboardTypePNG };
        let data = NSPasteboard::generalPasteboard().dataForType(png_type)?;
        Some(data.to_vec())
    }

    pub fn read_image_tiff() -> Option<Vec<u8>> {
        let tiff_type = unsafe { NSPasteboardTypeTIFF };
        let data = NSPasteboard::generalPasteboard().dataForType(tiff_type)?;
        Some(data.to_vec())
    }

    pub fn image_file_path() -> Option<String> {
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
            let path = std::path::PathBuf::from(path.to_string());
            if Self::path_looks_like_image(&path) {
                return Some(path.to_string_lossy().into_owned());
            }
        }
        None
    }

    fn path_looks_like_image(path: &std::path::Path) -> bool {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        IMAGE_EXTS.iter().any(|k| ext.eq_ignore_ascii_case(k))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Clipboard;
    use std::path::Path;

    #[test]
    fn image_extensions_detected_case_insensitively() {
        assert!(Clipboard::path_looks_like_image(Path::new(
            "/tmp/Screenshot.png"
        )));
        assert!(Clipboard::path_looks_like_image(Path::new("/tmp/a.JPG")));
        assert!(Clipboard::path_looks_like_image(Path::new("/tmp/a.jpeg")));
        assert!(!Clipboard::path_looks_like_image(Path::new(
            "/tmp/notes.txt"
        )));
        assert!(!Clipboard::path_looks_like_image(Path::new("/tmp/noext")));
    }
}
