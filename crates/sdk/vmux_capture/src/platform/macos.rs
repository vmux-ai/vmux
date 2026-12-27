#[cfg(feature = "screenshots")]
use std::ffi::c_void;
#[cfg(feature = "screenshots")]
use std::path::PathBuf;

use bevy_ecs::prelude::Entity;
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
use vmux_ecs::time::{CivilDateTime, CompactMillisStamp, Local, WallClock};

use crate::platform::CapturePlatform;
#[cfg(feature = "recording")]
use crate::recording::ports::{Completion, OpenRequest};
#[cfg(feature = "screenshots")]
use crate::screenshots::{CaptureScreenshotResponse, CapturedScreenshot};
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
        let access = ScreenCaptureAccess::MACOS_14;
        if !access.os_supported() {
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, "screenshot requires macOS 14 or later"),
            );
            return;
        }
        if !access.preflight() {
            access.request();
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, PERMISSION_MSG),
            );
            return;
        }
        let Some(window_id) = NativeWindow(window_entity).number() else {
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, "cannot resolve native window"),
            );
            return;
        };
        let capture = ScreenshotCapture {
            img_w,
            img_h,
            crop,
            request_id,
            base_dir,
            tx,
            wake,
        };
        let shareable_handler = RcBlock::new(
            move |content: *mut SCShareableContent, _err: *mut NSError| {
                if content.is_null() {
                    Host::deliver_screenshot(
                        &capture.tx,
                        &capture.wake,
                        Host::screenshot_error(
                            capture.request_id,
                            "SCShareableContent unavailable",
                        ),
                    );
                    return;
                }
                let content = unsafe { &*content };
                let windows = unsafe { content.windows() };
                let Some(window) = windows
                    .iter()
                    .find(|w| unsafe { w.windowID() } == window_id)
                else {
                    Host::deliver_screenshot(
                        &capture.tx,
                        &capture.wake,
                        Host::screenshot_error(capture.request_id, "vmux window not shareable"),
                    );
                    return;
                };
                capture.clone().capture_window(&window);
            },
        );
        unsafe {
            SCShareableContent::getShareableContentWithCompletionHandler(&shareable_handler);
        }
    }

    #[cfg(feature = "recording")]
    fn open_recording(request: OpenRequest, completion: Completion) -> Result<(), String> {
        RecordingHandle::open(request, completion)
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
            return Host::screenshot_error(self.request_id, "crop region is empty");
        }
        if let Err(e) = std::fs::create_dir_all(&self.base_dir) {
            return Host::screenshot_error(
                self.request_id,
                format!("cannot create {}: {e}", self.base_dir.display()),
            );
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
            return Host::screenshot_error(self.request_id, format!("cannot save screenshot: {e}"));
        }
        match Host::downscale_png(&rgba, MAX_INLINE_EDGE) {
            Ok((png, width, height)) => CaptureScreenshotResponse {
                request_id: self.request_id,
                result: Ok(CapturedScreenshot {
                    path,
                    png,
                    width,
                    height,
                }),
            },
            Err(e) => Host::screenshot_error(self.request_id, e),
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
                Host::deliver_screenshot(
                    &self.tx,
                    &self.wake,
                    Host::screenshot_error(self.request_id, "capture returned no image"),
                );
                return;
            }
            let image_ref = unsafe { &*image };
            let response = match image::RgbaImage::try_from(CapturedCgImage(image_ref)) {
                Ok(rgba) => self.save(rgba),
                Err(e) => Host::screenshot_error(self.request_id, e),
            };
            Host::deliver_screenshot(&self.tx, &self.wake, response);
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
