#[cfg(feature = "recording")]
use std::io;
#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
use std::io::Cursor;
#[cfg(feature = "recording")]
use std::path::Path;
#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "recording")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "recording")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "recording")]
use std::task::Waker;

#[cfg(feature = "screenshots")]
use bevy_ecs::prelude::Entity;
#[cfg(any(feature = "screenshots", feature = "recording"))]
use crossbeam_channel::Sender;

#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
use crate::CaptureSize;
#[cfg(feature = "recording")]
use crate::recording::ports::{Encoded, OpenRequest, Opened};
#[cfg(feature = "screenshots")]
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(all(feature = "recording", not(target_os = "macos")))]
pub(crate) use fallback::RecordingHandle;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(feature = "recording", target_os = "macos"))]
pub(crate) use macos::RecordingHandle;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(all(feature = "recording", any(target_os = "macos", test)))]
pub(crate) mod gif_encode;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(feature = "recording")]
#[derive(Clone)]
pub(crate) struct Completion {
    #[cfg(any(target_os = "macos", test))]
    opened: Sender<Opened>,
    #[cfg(any(target_os = "macos", test))]
    encoded: Sender<Encoded>,
    wake: Arc<Mutex<Option<Waker>>>,
}

#[cfg(feature = "recording")]
impl From<(Sender<Opened>, Sender<Encoded>, Option<Waker>)> for Completion {
    fn from((_opened, _encoded, wake): (Sender<Opened>, Sender<Encoded>, Option<Waker>)) -> Self {
        Self {
            #[cfg(any(target_os = "macos", test))]
            opened: _opened,
            #[cfg(any(target_os = "macos", test))]
            encoded: _encoded,
            wake: Arc::new(Mutex::new(wake)),
        }
    }
}

#[cfg(feature = "recording")]
impl Completion {
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn opened(&self, receipt: Opened) {
        if let Err(error) = self.opened.send(receipt)
            && let Some(handle) = error.0.handle
        {
            handle.0.finish();
        }
        self.wake();
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn encoded(&self, receipt: Encoded) {
        let _ = self.encoded.send(receipt);
        self.wake();
    }

    pub(crate) fn set_waker(&self, waker: &Waker) {
        let mut slot = self
            .wake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot
            .as_ref()
            .is_none_or(|current| !current.will_wake(waker))
        {
            *slot = Some(waker.clone());
        }
    }

    pub(crate) fn wake(&self) {
        let waker = self
            .wake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }
}

#[cfg(feature = "recording")]
static RENAME_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) trait CapturePlatform {
    #[cfg(feature = "screenshots")]
    #[allow(clippy::too_many_arguments)]
    fn capture_screenshot(
        window_entity: Entity,
        img_w: u32,
        img_h: u32,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        base_dir: PathBuf,
        tx: Sender<CaptureScreenshotResponse>,
        wake: Option<WakeFn>,
    );

    #[cfg(feature = "screenshots")]
    fn screenshot_error(
        request_id: [u8; 16],
        message: impl Into<String>,
    ) -> CaptureScreenshotResponse {
        CaptureScreenshotResponse {
            request_id,
            result: Err(message.into()),
        }
    }

    #[cfg(feature = "screenshots")]
    fn deliver_screenshot(
        tx: &Sender<CaptureScreenshotResponse>,
        wake: &Option<WakeFn>,
        response: CaptureScreenshotResponse,
    ) {
        let _ = tx.send(response);
        if let Some(w) = wake {
            w();
        }
    }

    #[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
    fn downscale_png(img: &image::RgbaImage, max_edge: u32) -> Result<(Vec<u8>, u32, u32), String> {
        let size = CaptureSize::new(img.width(), img.height()).downscaled(max_edge);
        let dynimg = image::DynamicImage::ImageRgba8(img.clone());
        let scaled = if (size.width, size.height) == (img.width(), img.height()) {
            dynimg
        } else {
            dynimg.resize_exact(
                size.width,
                size.height,
                image::imageops::FilterType::Lanczos3,
            )
        };
        let mut buf = Cursor::new(Vec::new());
        scaled
            .write_to(&mut buf, image::ImageFormat::Png)
            .map_err(|e| format!("png encode failed: {e}"))?;
        Ok((buf.into_inner(), size.width, size.height))
    }

    #[cfg(feature = "recording")]
    fn open_recording(request: OpenRequest, completion: Completion) -> Result<(), String>;

    #[cfg(feature = "recording")]
    fn replace_file(source: &Path, target: &Path) -> io::Result<()> {
        match std::fs::rename(source, target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                Self::copy_replace(source, target)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(feature = "recording")]
    fn copy_replace(source: &Path, target: &Path) -> io::Result<()> {
        let parent = target.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "rename target parent is unavailable",
            )
        })?;
        let sequence = RENAME_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!(
            ".vmux-capture-{}-{sequence}.tmp",
            std::process::id()
        ));
        let mut reader = std::fs::OpenOptions::new().read(true).open(source)?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)?;
        let write_result = io::copy(&mut reader, &mut writer).and_then(|_| writer.sync_all());
        drop(writer);
        drop(reader);
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = std::fs::rename(&staging, target) {
            let _ = std::fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = std::fs::remove_file(source)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "recording"))]
mod tests {
    use super::*;

    #[test]
    fn copy_replace_copies_syncs_replaces_and_removes_source() {
        let source_dir = tempfile::tempdir().unwrap();
        let target_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("recording.mp4");
        let target = target_dir.path().join("published.mp4");
        std::fs::write(&source, b"encoded video payload").unwrap();

        Host::copy_replace(&source, &target).unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"encoded video payload");
        assert!(!source.exists());
        let leftover = std::fs::read_dir(target_dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with(".tmp"))
            })
            .count();
        assert_eq!(leftover, 0);
    }

    #[test]
    fn copy_replace_cleans_up_staging_and_preserves_source_when_target_fails() {
        let source_dir = tempfile::tempdir().unwrap();
        let target_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("recording.mp4");
        let target = target_dir.path().join("blocked.mp4");
        std::fs::write(&source, b"encoded video payload").unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("nested"), b"keep").unwrap();

        assert!(Host::copy_replace(&source, &target).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"encoded video payload");
        let leftover = std::fs::read_dir(target_dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with(".tmp"))
            })
            .count();
        assert_eq!(leftover, 0);
    }
}
