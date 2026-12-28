use tracing::warn;

use super::{
    ClipboardHasImage, ClipboardHtmlRead, ClipboardHtmlWrite, ClipboardImageFilePath,
    ClipboardImagePng, ClipboardImageTiff, ClipboardQuery, ClipboardTextRead, ClipboardTextWrite,
};

impl From<&str> for ClipboardTextWrite {
    fn from(_text: &str) -> Self {
        warn!("clipboard write not implemented on this platform");
        Self(false)
    }
}

impl From<ClipboardQuery> for ClipboardTextRead {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

impl From<&str> for ClipboardHtmlWrite {
    fn from(_html: &str) -> Self {
        warn!("clipboard html write not implemented on this platform");
        Self(false)
    }
}

impl From<ClipboardQuery> for ClipboardHtmlRead {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

impl From<ClipboardQuery> for ClipboardHasImage {
    fn from(_: ClipboardQuery) -> Self {
        Self(false)
    }
}

impl From<ClipboardQuery> for ClipboardImagePng {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

impl From<ClipboardQuery> for ClipboardImageTiff {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

impl From<ClipboardQuery> for ClipboardImageFilePath {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}
