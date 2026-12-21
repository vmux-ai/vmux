#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "recording")]
use std::sync::Arc;

#[cfg(feature = "screenshots")]
use bevy_ecs::prelude::Entity;
#[cfg(feature = "screenshots")]
use crossbeam_channel::Sender;

#[cfg(feature = "recording")]
use crate::recording::ports::OpenCapture;
#[cfg(feature = "screenshots")]
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;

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

    #[cfg(feature = "recording")]
    fn recording_backend() -> Arc<dyn OpenCapture>;
}
