#[cfg(feature = "screenshots")]
use std::ffi::c_void;
#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "screenshots")]
use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_winit::WINIT_WINDOWS;
#[cfg(feature = "screenshots")]
use block2::RcBlock;
#[cfg(feature = "screenshots")]
use crossbeam_channel::Sender;
#[cfg(feature = "screenshots")]
use objc2::AllocAnyThread;
use objc2_app_kit::NSView;
#[cfg(feature = "screenshots")]
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
#[cfg(feature = "screenshots")]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
};
#[cfg(feature = "screenshots")]
use objc2_foundation::NSError;
use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};
#[cfg(feature = "screenshots")]
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(feature = "screenshots")]
use vmux_ecs::JobWake;
#[cfg(feature = "screenshots")]
use vmux_ecs::time::{CivilDateTime, CompactMillisStamp, Local, TimeWake, WallClock};

#[cfg(feature = "screenshots")]
use super::{DownscaledPng, ScreenshotDelivered, ScreenshotErrorResponse};
#[cfg(feature = "recording")]
use crate::recording::lifecycle::{OpenStage, OpenSubmissionOutcome, PendingOpen};
#[cfg(feature = "recording")]
use crate::recording::ports::CapturePorts;
#[cfg(all(feature = "recording", test))]
use crate::recording::ports::TestOpenBackend;
#[cfg(feature = "screenshots")]
use crate::screenshots::{
    CaptureScreenshotRequest, CaptureScreenshotResponse, CapturedScreenshot, ScreenshotBridge,
    ScreenshotStage,
};
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

#[cfg(feature = "recording")]
pub(crate) use recording::RecordingHandle;

#[cfg(feature = "recording")]
mod av_writer;
#[cfg(feature = "recording")]
mod pixel_buffer;
#[cfg(feature = "recording")]
mod recording;
#[cfg(feature = "recording")]
mod recording_encode;

#[cfg(feature = "screenshots")]
const MAX_INLINE_EDGE: u32 = 1568;
#[cfg(feature = "screenshots")]
const PERMISSION_MSG: &str = "Screen Recording permission required - grant it in System Settings > \
Privacy & Security > Screen Recording, then call screenshot again.";

unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[derive(Default)]
pub(crate) struct PlatformCapturePlugin {
    pub(crate) screenshots: bool,
    pub(crate) recording: bool,
}

impl Plugin for PlatformCapturePlugin {
    fn build(&self, app: &mut App) {
        let _ = (self.screenshots, self.recording);
        #[cfg(feature = "screenshots")]
        if self.screenshots {
            app.add_systems(Update, start_screenshots.in_set(ScreenshotStage::Start));
        }
        #[cfg(feature = "recording")]
        if self.recording {
            app.add_systems(Update, submit_open_recording.in_set(OpenStage::Submit));
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(feature = "screenshots")]
fn start_screenshots(
    _non_send: NonSendMarker,
    mut reader: MessageReader<CaptureScreenshotRequest>,
    bridge: Query<&ScreenshotBridge>,
    job_wake: Option<Res<JobWake>>,
    time_wake: Option<Res<TimeWake>>,
) {
    let Ok(bridge) = bridge.single() else {
        return;
    };
    let wake = job_wake
        .map(|wake| wake.0.clone())
        .or_else(|| time_wake.map(|wake| wake.0.clone()))
        .map(|waker| Arc::new(move || waker.wake_by_ref()) as WakeFn);
    for req in reader.read() {
        let tx = bridge.tx.clone();
        let wake = wake.clone();
        let request_id = req.request_id;
        let access = ScreenCaptureAccess::MACOS_14;
        if !access.os_supported() {
            let _ = ScreenshotDelivered::from((
                &tx,
                &wake,
                ScreenshotErrorResponse::from((
                    request_id,
                    "screenshot requires macOS 14 or later",
                ))
                .0,
            ));
            continue;
        }
        if !access.preflight() {
            access.request();
            let _ = ScreenshotDelivered::from((
                &tx,
                &wake,
                ScreenshotErrorResponse::from((request_id, PERMISSION_MSG)).0,
            ));
            continue;
        }
        let Some(window_id) = NativeWindow(req.target.window).number() else {
            let _ = ScreenshotDelivered::from((
                &tx,
                &wake,
                ScreenshotErrorResponse::from((request_id, "cannot resolve native window")).0,
            ));
            continue;
        };
        let capture = ScreenshotCapture {
            img_w: req.target.size.width,
            img_h: req.target.size.height,
            crop: req.target.crop,
            request_id,
            base_dir: req.output_dir.clone(),
            tx,
            wake,
        };
        let shareable_handler = RcBlock::new(
            move |content: *mut SCShareableContent, _err: *mut NSError| {
                if content.is_null() {
                    let _ = ScreenshotDelivered::from((
                        &capture.tx,
                        &capture.wake,
                        ScreenshotErrorResponse::from((
                            capture.request_id,
                            "SCShareableContent unavailable",
                        ))
                        .0,
                    ));
                    return;
                }
                let content = unsafe { &*content };
                let windows = unsafe { content.windows() };
                let Some(window) = windows
                    .iter()
                    .find(|w| unsafe { w.windowID() } == window_id)
                else {
                    let _ = ScreenshotDelivered::from((
                        &capture.tx,
                        &capture.wake,
                        ScreenshotErrorResponse::from((
                            capture.request_id,
                            "vmux window not shareable",
                        ))
                        .0,
                    ));
                    return;
                };
                capture.clone().capture_window(&window);
            },
        );
        unsafe {
            SCShareableContent::getShareableContentWithCompletionHandler(&shareable_handler);
        }
    }
}

#[cfg(feature = "recording")]
fn submit_open_recording(
    _non_send: NonSendMarker,
    ports: Query<&CapturePorts>,
    #[cfg(test)] test_backend: Option<Res<TestOpenBackend>>,
    mut requests: Query<(Entity, &mut PendingOpen)>,
    mut commands: Commands,
) {
    #[cfg(test)]
    if test_backend.is_some() {
        return;
    }
    let Ok(ports) = ports.single() else {
        return;
    };
    for (entity, mut pending) in &mut requests {
        let Some(request) = pending.0.take() else {
            continue;
        };
        let result = RecordingHandle::open(request, ports.completion.clone());
        commands
            .entity(entity)
            .remove::<PendingOpen>()
            .insert(OpenSubmissionOutcome(result));
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScreenCaptureAccess {
    min_major: isize,
}

impl ScreenCaptureAccess {
    pub(super) const MACOS_14: Self = Self { min_major: 14 };

    pub(super) fn preflight(self) -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    pub(super) fn request(self) -> bool {
        unsafe { CGRequestScreenCaptureAccess() }
    }

    pub(super) fn os_supported(self) -> bool {
        let version = NSOperatingSystemVersion {
            majorVersion: self.min_major,
            minorVersion: 0,
            patchVersion: 0,
        };
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
    }
}

#[derive(Clone, Copy)]
pub(super) struct NativeWindow(pub(super) Entity);

impl NativeWindow {
    pub(super) fn number(self) -> Option<u32> {
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let win = winit_windows.get_window(self.0)?;
            let handle = win.window_handle().ok()?;
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return None;
            };
            let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
            let window = view.window()?;
            Some(window.windowNumber() as u32)
        })
    }
}

#[cfg(feature = "screenshots")]
struct CapturedCgImage<'a>(&'a CGImage);

#[cfg(feature = "screenshots")]
impl TryFrom<CapturedCgImage<'_>> for image::RgbaImage {
    type Error = String;

    fn try_from(image: CapturedCgImage<'_>) -> Result<Self, Self::Error> {
        let width = CGImage::width(Some(image.0)) as u32;
        let height = CGImage::height(Some(image.0)) as u32;
        if width == 0 || height == 0 {
            return Err("captured image has zero dimension".into());
        }
        let bytes_per_row = width as usize * 4;
        let mut buf = vec![0u8; bytes_per_row * height as usize];
        let color_space = CGColorSpace::new_device_rgb().ok_or("failed to create color space")?;
        let ctx = unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr() as *mut c_void,
                width as usize,
                height as usize,
                8,
                bytes_per_row,
                Some(&color_space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .ok_or("failed to create bitmap context")?;
        let rect = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(width as f64, height as f64),
        );
        CGContext::draw_image(Some(&ctx), rect, Some(image.0));
        drop(ctx);
        image::RgbaImage::from_raw(width, height, buf).ok_or_else(|| "pixel buffer mismatch".into())
    }
}

#[cfg(feature = "screenshots")]
#[derive(Clone)]
struct ScreenshotCapture {
    img_w: u32,
    img_h: u32,
    crop: Option<CropRect>,
    request_id: [u8; 16],
    base_dir: PathBuf,
    tx: Sender<CaptureScreenshotResponse>,
    wake: Option<WakeFn>,
}

#[cfg(feature = "screenshots")]
impl ScreenshotCapture {
    fn save(&self, mut rgba: image::RgbaImage) -> CaptureScreenshotResponse {
        if let Some(c) = self.crop {
            rgba = image::imageops::crop_imm(&rgba, c.x, c.y, c.w, c.h).to_image();
        }
        if rgba.width() == 0 || rgba.height() == 0 {
            return ScreenshotErrorResponse::from((self.request_id, "crop region is empty")).0;
        }
        if let Err(e) = std::fs::create_dir_all(&self.base_dir) {
            return ScreenshotErrorResponse::from((
                self.request_id,
                format!("cannot create {}: {e}", self.base_dir.display()),
            ))
            .0;
        }
        let rid: String = self.request_id[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let path = self.base_dir.join(format!(
            "vmux-{}-{rid}.png",
            CompactMillisStamp(CivilDateTime::from(Local(WallClock)))
        ));
        if let Err(e) = rgba.save(&path) {
            return ScreenshotErrorResponse::from((
                self.request_id,
                format!("cannot save screenshot: {e}"),
            ))
            .0;
        }
        match DownscaledPng::try_from((&rgba, MAX_INLINE_EDGE)) {
            Ok(encoded) => CaptureScreenshotResponse {
                request_id: self.request_id,
                result: Ok(CapturedScreenshot {
                    path,
                    png: encoded.bytes,
                    width: encoded.width,
                    height: encoded.height,
                }),
            },
            Err(e) => ScreenshotErrorResponse::from((self.request_id, e)).0,
        }
    }

    fn capture_window(self, window: &SCWindow) {
        let filter = unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window)
        };
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(self.img_w as usize);
            config.setHeight(self.img_h as usize);
            config.setShowsCursor(false);
        }
        let capture_handler = RcBlock::new(move |image: *mut CGImage, _err: *mut NSError| {
            if image.is_null() {
                let _ = ScreenshotDelivered::from((
                    &self.tx,
                    &self.wake,
                    ScreenshotErrorResponse::from((self.request_id, "capture returned no image")).0,
                ));
                return;
            }
            let image_ref = unsafe { &*image };
            let response = match image::RgbaImage::try_from(CapturedCgImage(image_ref)) {
                Ok(rgba) => self.save(rgba),
                Err(e) => ScreenshotErrorResponse::from((self.request_id, e)).0,
            };
            let _ = ScreenshotDelivered::from((&self.tx, &self.wake, response));
        });
        unsafe {
            SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                &filter,
                &config,
                Some(&*capture_handler),
            );
        }
    }
}
