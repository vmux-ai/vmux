#[cfg(feature = "screenshots")]
use std::ffi::c_void;
#[cfg(feature = "screenshots")]
use std::path::PathBuf;
#[cfg(feature = "recording")]
use std::sync::Arc;

#[cfg(feature = "screenshots")]
use bevy_ecs::prelude::Entity;
#[cfg(feature = "screenshots")]
use bevy_winit::WINIT_WINDOWS;
#[cfg(feature = "screenshots")]
use block2::RcBlock;
#[cfg(feature = "screenshots")]
use crossbeam_channel::Sender;
#[cfg(feature = "screenshots")]
use objc2::AllocAnyThread;
#[cfg(feature = "screenshots")]
use objc2_app_kit::NSView;
#[cfg(feature = "screenshots")]
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
#[cfg(feature = "screenshots")]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
};
#[cfg(feature = "screenshots")]
use objc2_foundation::{NSError, NSOperatingSystemVersion, NSProcessInfo};
#[cfg(feature = "screenshots")]
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
#[cfg(feature = "screenshots")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(feature = "screenshots")]
use crate::driver::screenshot::NativeScreenshot;
use crate::platform::CapturePlatform;
#[cfg(feature = "recording")]
use crate::recording::ports::OpenCapture;
#[cfg(feature = "screenshots")]
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(feature = "screenshots")]
use crate::{CropRect, WakeFn};

#[cfg(feature = "screenshots")]
const PERMISSION_MSG: &str = "Screen Recording permission required - grant it in System Settings > \
Privacy & Security > Screen Recording, then call screenshot again.";

#[cfg(feature = "screenshots")]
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
            NativeScreenshot::finish(
                &tx,
                &wake,
                NativeScreenshot::err_response(request_id, "screenshot requires macOS 14 or later"),
            );
            return;
        }
        if !unsafe { CGPreflightScreenCaptureAccess() } {
            unsafe {
                CGRequestScreenCaptureAccess();
            }
            NativeScreenshot::finish(
                &tx,
                &wake,
                NativeScreenshot::err_response(request_id, PERMISSION_MSG),
            );
            return;
        }
        let Some(window_id) = Self::window_number(window_entity) else {
            NativeScreenshot::finish(
                &tx,
                &wake,
                NativeScreenshot::err_response(request_id, "cannot resolve native window"),
            );
            return;
        };
        let shareable_handler = RcBlock::new(
            move |content: *mut SCShareableContent, _err: *mut NSError| {
                if content.is_null() {
                    NativeScreenshot::finish(
                        &tx,
                        &wake,
                        NativeScreenshot::err_response(
                            request_id,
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
                    NativeScreenshot::finish(
                        &tx,
                        &wake,
                        NativeScreenshot::err_response(request_id, "vmux window not shareable"),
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
        Arc::new(crate::driver::recording::Backend)
    }
}

#[cfg(feature = "screenshots")]
impl Host {
    fn window_number(window_entity: Entity) -> Option<u32> {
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

    fn os_at_least_14() -> bool {
        let version = NSOperatingSystemVersion {
            majorVersion: 14,
            minorVersion: 0,
            patchVersion: 0,
        };
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(version)
    }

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
                NativeScreenshot::finish(
                    &tx,
                    &wake,
                    NativeScreenshot::err_response(request_id, "capture returned no image"),
                );
                return;
            }
            let image_ref = unsafe { &*image };
            let response = match Self::cgimage_to_rgba(image_ref) {
                Ok(rgba) => {
                    NativeScreenshot::encode_and_save(rgba, crop, request_id, base_dir.clone())
                }
                Err(e) => NativeScreenshot::err_response(request_id, e),
            };
            NativeScreenshot::finish(&tx, &wake, response);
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
