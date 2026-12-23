#[cfg(feature = "screenshots")]
use std::path::PathBuf;

#[cfg(feature = "screenshots")]
use bevy_ecs::prelude::Entity;
#[cfg(feature = "screenshots")]
use crossbeam_channel::Sender;

use crate::platform::CapturePlatform;
#[cfg(feature = "recording")]
use crate::recording::ports::{CaptureControl, Completion, OpenRequest};
#[cfg(feature = "screenshots")]
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

pub(crate) struct Host;

#[cfg(feature = "recording")]
#[derive(Clone)]
pub(crate) enum RecordingHandle {}

#[cfg(feature = "recording")]
impl CaptureControl for RecordingHandle {
    fn pause(&self) {
        match *self {}
    }

    fn resume(&self) {
        match *self {}
    }

    fn finish(&self) {
        match *self {}
    }
}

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
        Self::deliver_screenshot(
            &tx,
            &wake,
            Self::screenshot_error(request_id, "screenshots are only supported on macOS"),
        );
    }

    #[cfg(feature = "recording")]
    fn open_recording(_request: OpenRequest, _completion: Completion) -> Result<(), String> {
        Err("recording is only supported on macOS".into())
    }
}
