#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "recording")]
use std::sync::Arc;

#[cfg(feature = "screenshots")]
use bevy_ecs::prelude::Entity;
#[cfg(feature = "screenshots")]
use crossbeam_channel::Sender;

#[cfg(feature = "screenshots")]
use crate::driver::screenshot::NativeScreenshot;
use crate::platform::CapturePlatform;
#[cfg(feature = "recording")]
use crate::recording::ports::{Completion, OpenCapture, OpenRequest};
#[cfg(feature = "screenshots")]
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

pub(crate) struct Host;

impl CapturePlatform for Host {
    #[cfg(feature = "screenshots")]
    fn capture_screenshot(
        window_entity: Entity,
        img_w: u32,
        img_h: u32,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        base_dir: PathBuf,
        tx: Sender<CaptureScreenshotResponse>,
        wake: Option<WakeFn>,
    ) {
        let _ = (window_entity, img_w, img_h, crop, base_dir);
        NativeScreenshot::finish(
            &tx,
            &wake,
            NativeScreenshot::err_response(request_id, "screenshots are only supported on macOS"),
        );
    }

    #[cfg(feature = "recording")]
    fn recording_backend() -> Arc<dyn OpenCapture> {
        Arc::new(UnsupportedRecording)
    }
}

#[cfg(feature = "recording")]
struct UnsupportedRecording;

#[cfg(feature = "recording")]
impl OpenCapture for UnsupportedRecording {
    fn open(&self, _request: OpenRequest, _completion: Completion) -> Result<(), String> {
        Err("recording is only supported on macOS".into())
    }
}
