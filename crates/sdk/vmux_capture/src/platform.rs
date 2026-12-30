#[cfg(feature = "recording")]
use std::fs::{self, OpenOptions};
#[cfg(feature = "recording")]
use std::io;
#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
use std::io::Cursor;
#[cfg(feature = "recording")]
use std::path::Path;
#[cfg(feature = "recording")]
use std::process;
#[cfg(feature = "recording")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "recording")]
use std::task::Waker;

#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
use image::imageops::FilterType;
#[cfg(any(feature = "screenshots", feature = "recording"))]
use vmux_ecs::channel::ChannelSender;

#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
use crate::Size;
#[cfg(feature = "screenshots")]
use crate::WakeFn;
#[cfg(feature = "recording")]
use crate::recording::ports::{Encoded, Opened};
#[cfg(feature = "screenshots")]
use crate::screenshots::ScreenshotResponse;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::PlatformCapturePlugin;
#[cfg(all(feature = "recording", not(target_os = "macos")))]
pub(crate) use fallback::RecordingHandle;
#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformCapturePlugin;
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
    opened: ChannelSender<Opened>,
    encoded: ChannelSender<Encoded>,
}

#[cfg(feature = "recording")]
impl From<(ChannelSender<Opened>, ChannelSender<Encoded>)> for Completion {
    fn from((opened, encoded): (ChannelSender<Opened>, ChannelSender<Encoded>)) -> Self {
        Self { opened, encoded }
    }
}

#[cfg(feature = "recording")]
#[derive(Clone, Copy)]
pub(crate) struct CompletionDelivered;

#[cfg(feature = "recording")]
#[derive(Clone, Copy)]
pub(crate) struct RecordingControlApplied;

#[cfg(all(feature = "recording", any(target_os = "macos", test)))]
impl From<(&Completion, Opened)> for CompletionDelivered {
    fn from((completion, receipt): (&Completion, Opened)) -> Self {
        if let Err(error) = completion.opened.send(receipt)
            && let Some(handle) = error.into_inner().handle
        {
            let () = <()>::from(&handle.0);
        }
        Self
    }
}

#[cfg(all(feature = "recording", any(target_os = "macos", test)))]
impl From<(&Completion, Encoded)> for CompletionDelivered {
    fn from((completion, receipt): (&Completion, Encoded)) -> Self {
        let _ = completion.encoded.send(receipt);
        Self
    }
}

#[cfg(feature = "recording")]
impl From<(&Completion, &Waker)> for CompletionDelivered {
    fn from((completion, waker): (&Completion, &Waker)) -> Self {
        completion.opened.bind_waker(waker.clone());
        completion.encoded.bind_waker(waker.clone());
        Self
    }
}

#[cfg(feature = "screenshots")]
impl From<([u8; 16], String)> for ScreenshotResponse {
    fn from((request_id, message): ([u8; 16], String)) -> Self {
        Self {
            request_id,
            result: Err(message),
        }
    }
}

#[cfg(feature = "screenshots")]
impl From<([u8; 16], &str)> for ScreenshotResponse {
    fn from((request_id, message): ([u8; 16], &str)) -> Self {
        Self::from((request_id, message.to_string()))
    }
}

#[cfg(feature = "screenshots")]
#[derive(Clone, Copy)]
pub(crate) struct ScreenshotDelivered;

#[cfg(feature = "screenshots")]
impl
    From<(
        &ChannelSender<ScreenshotResponse>,
        &Option<WakeFn>,
        ScreenshotResponse,
    )> for ScreenshotDelivered
{
    fn from(
        (tx, wake, response): (
            &ChannelSender<ScreenshotResponse>,
            &Option<WakeFn>,
            ScreenshotResponse,
        ),
    ) -> Self {
        let _ = tx.send(response);
        if let Some(w) = wake {
            w();
        }
        Self
    }
}

#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
pub(crate) struct DownscaledPng {
    pub(crate) bytes: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[cfg(all(feature = "screenshots", any(target_os = "macos", test)))]
impl TryFrom<(&image::RgbaImage, u32)> for DownscaledPng {
    type Error = String;

    fn try_from((img, max_edge): (&image::RgbaImage, u32)) -> Result<Self, Self::Error> {
        let size = Size::from((Size::from((img.width(), img.height())), max_edge));
        let dynimg = image::DynamicImage::ImageRgba8(img.clone());
        let scaled = if (size.width, size.height) == (img.width(), img.height()) {
            dynimg
        } else {
            dynimg.resize_exact(size.width, size.height, FilterType::Lanczos3)
        };
        let mut buf = Cursor::new(Vec::new());
        scaled
            .write_to(&mut buf, image::ImageFormat::Png)
            .map_err(|e| format!("png encode failed: {e}"))?;
        Ok(Self {
            bytes: buf.into_inner(),
            width: size.width,
            height: size.height,
        })
    }
}

#[cfg(feature = "recording")]
static RENAME_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "recording")]
#[derive(Clone, Copy)]
pub(crate) struct ReplacedFile;

#[cfg(feature = "recording")]
impl TryFrom<(&Path, &Path)> for ReplacedFile {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        match fs::rename(source, target) {
            Ok(()) => Ok(Self),
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                let _ = CopiedFile::try_from((source, target))?;
                Ok(Self)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(feature = "recording")]
#[derive(Clone, Copy)]
pub(crate) struct CopiedFile;

#[cfg(feature = "recording")]
impl TryFrom<(&Path, &Path)> for CopiedFile {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let parent = target.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "rename target parent is unavailable",
            )
        })?;
        let sequence = RENAME_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!(".vmux-capture-{}-{sequence}.tmp", process::id()));
        let mut reader = OpenOptions::new().read(true).open(source)?;
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)?;
        let write_result = io::copy(&mut reader, &mut writer).and_then(|_| writer.sync_all());
        drop(writer);
        drop(reader);
        if let Err(error) = write_result {
            let _ = fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = fs::rename(&staging, target) {
            let _ = fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = fs::remove_file(source)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        Ok(Self)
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
        fs::write(&source, b"encoded video payload").unwrap();

        let _ = CopiedFile::try_from((source.as_path(), target.as_path())).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"encoded video payload");
        assert!(!source.exists());
        let leftover = fs::read_dir(target_dir.path())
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
        fs::write(&source, b"encoded video payload").unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("nested"), b"keep").unwrap();

        assert!(CopiedFile::try_from((source.as_path(), target.as_path())).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"encoded video payload");
        let leftover = fs::read_dir(target_dir.path())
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
