#[cfg(feature = "screenshots")]
use std::ffi::c_void;
#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "recording")]
use std::sync::Arc;
#[cfg(feature = "recording")]
use std::time::Instant;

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

use crate::platform::CapturePlatform;
#[cfg(feature = "recording")]
use crate::recording::ports::OpenCapture;
#[cfg(feature = "screenshots")]
use crate::screenshots::{CaptureScreenshotResponse, CapturedScreenshot};
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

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
        if !Self::os_at_least_14() {
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, "screenshot requires macOS 14 or later"),
            );
            return;
        }
        if !Self::preflight_screen_capture_access() {
            Self::request_screen_capture_access();
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, PERMISSION_MSG),
            );
            return;
        }
        let Some(window_id) = Self::window_number(window_entity) else {
            Self::deliver_screenshot(
                &tx,
                &wake,
                Self::screenshot_error(request_id, "cannot resolve native window"),
            );
            return;
        };
        let shareable_handler = RcBlock::new(
            move |content: *mut SCShareableContent, _err: *mut NSError| {
                if content.is_null() {
                    Self::deliver_screenshot(
                        &tx,
                        &wake,
                        Self::screenshot_error(request_id, "SCShareableContent unavailable"),
                    );
                    return;
                }
                let content = unsafe { &*content };
                let windows = unsafe { content.windows() };
                let Some(window) = windows
                    .iter()
                    .find(|w| unsafe { w.windowID() } == window_id)
                else {
                    Self::deliver_screenshot(
                        &tx,
                        &wake,
                        Self::screenshot_error(request_id, "vmux window not shareable"),
                    );
                    return;
                };
                Self::capture_window(
                    &window,
                    img_w,
                    img_h,
                    crop,
                    request_id,
                    base_dir.clone(),
                    tx.clone(),
                    wake.clone(),
                );
            },
        );
        unsafe {
            SCShareableContent::getShareableContentWithCompletionHandler(&shareable_handler);
        }
    }

    #[cfg(feature = "recording")]
    fn recording_backend() -> Arc<dyn OpenCapture> {
        Arc::new(recording::Backend)
    }
}

impl Host {
    pub(super) fn preflight_screen_capture_access() -> bool {
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    pub(super) fn request_screen_capture_access() -> bool {
        unsafe { CGRequestScreenCaptureAccess() }
    }

    pub(super) fn window_number(window_entity: Entity) -> Option<u32> {
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let win = winit_windows.get_window(window_entity)?;
            let handle = win.window_handle().ok()?;
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return None;
            };
            let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
            let window = view.window()?;
            Some(window.windowNumber() as u32)
        })
    }

    pub(super) fn os_at_least_14() -> bool {
        let version = NSOperatingSystemVersion {
            majorVersion: 14,
            minorVersion: 0,
            patchVersion: 0,
        };
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
    }

    #[cfg(feature = "recording")]
    pub(super) fn monotonic_now() -> Instant {
        Instant::now()
    }

    #[cfg(feature = "recording")]
    pub(super) fn elapsed_ms(start: Instant) -> u64 {
        start.elapsed().as_millis() as u64
    }

    #[cfg(feature = "screenshots")]
    fn cgimage_to_rgba(image: &CGImage) -> Result<image::RgbaImage, String> {
        let width = CGImage::width(Some(image)) as u32;
        let height = CGImage::height(Some(image)) as u32;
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
        CGContext::draw_image(Some(&ctx), rect, Some(image));
        drop(ctx);
        image::RgbaImage::from_raw(width, height, buf).ok_or_else(|| "pixel buffer mismatch".into())
    }

    #[cfg(feature = "screenshots")]
    fn save_screenshot(
        mut rgba: image::RgbaImage,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        dir: PathBuf,
    ) -> CaptureScreenshotResponse {
        if let Some(c) = crop {
            rgba = image::imageops::crop_imm(&rgba, c.x, c.y, c.w, c.h).to_image();
        }
        if rgba.width() == 0 || rgba.height() == 0 {
            return Self::screenshot_error(request_id, "crop region is empty");
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Self::screenshot_error(
                request_id,
                format!("cannot create {}: {e}", dir.display()),
            );
        }
        let rid: String = request_id[..8].iter().map(|b| format!("{b:02x}")).collect();
        let path = dir.join(format!(
            "vmux-{}-{rid}.png",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        ));
        if let Err(e) = rgba.save(&path) {
            return Self::screenshot_error(request_id, format!("cannot save screenshot: {e}"));
        }
        match Self::downscale_png(&rgba, MAX_INLINE_EDGE) {
            Ok((png, width, height)) => CaptureScreenshotResponse {
                request_id,
                result: Ok(CapturedScreenshot {
                    path,
                    png,
                    width,
                    height,
                }),
            },
            Err(e) => Self::screenshot_error(request_id, e),
        }
    }

    #[cfg(feature = "screenshots")]
    #[allow(clippy::too_many_arguments)]
    fn capture_window(
        window: &SCWindow,
        img_w: u32,
        img_h: u32,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        base_dir: PathBuf,
        tx: Sender<CaptureScreenshotResponse>,
        wake: Option<WakeFn>,
    ) {
        let filter = unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), window)
        };
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(img_w as usize);
            config.setHeight(img_h as usize);
            config.setShowsCursor(false);
        }
        let capture_handler = RcBlock::new(move |image: *mut CGImage, _err: *mut NSError| {
            if image.is_null() {
                Self::deliver_screenshot(
                    &tx,
                    &wake,
                    Self::screenshot_error(request_id, "capture returned no image"),
                );
                return;
            }
            let image_ref = unsafe { &*image };
            let response = match Self::cgimage_to_rgba(image_ref) {
                Ok(rgba) => Self::save_screenshot(rgba, crop, request_id, base_dir.clone()),
                Err(e) => Self::screenshot_error(request_id, e),
            };
            Self::deliver_screenshot(&tx, &wake, response);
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
