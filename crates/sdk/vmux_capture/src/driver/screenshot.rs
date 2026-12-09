#[cfg(any(target_os = "macos", test))]
use std::io::Cursor;
use std::path::PathBuf;

use bevy_ecs::prelude::Entity;
#[cfg(target_os = "macos")]
use bevy_winit::WINIT_WINDOWS;
use crossbeam_channel::Sender;
#[cfg(target_os = "macos")]
use objc2_app_kit::NSView;
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(any(target_os = "macos", test))]
use crate::CaptureSize;
use crate::screenshots::CaptureScreenshotResponse;
#[cfg(target_os = "macos")]
use crate::screenshots::CapturedScreenshot;
use crate::{CropRect, WakeFn};

pub(crate) struct NativeScreenshot;

impl NativeScreenshot {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    const MAX_INLINE_EDGE: u32 = 1568;
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    const PERMISSION_MSG: &'static str = "Screen Recording permission required - grant it in System Settings > \
Privacy & Security > Screen Recording, then call screenshot again.";

    pub(crate) fn err_response(
        request_id: [u8; 16],
        message: impl Into<String>,
    ) -> CaptureScreenshotResponse {
        CaptureScreenshotResponse {
            request_id,
            result: Err(message.into()),
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn encode_downscaled_png(
        img: &image::RgbaImage,
        max_edge: u32,
    ) -> Result<(Vec<u8>, u32, u32), String> {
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture(
        window_entity: Entity,
        img_w: u32,
        img_h: u32,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        base_dir: PathBuf,
        tx: Sender<CaptureScreenshotResponse>,
        wake: Option<WakeFn>,
    ) {
        #[cfg(target_os = "macos")]
        Self::capture_macos(
            window_entity,
            img_w,
            img_h,
            crop,
            request_id,
            base_dir,
            tx,
            wake,
        );
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window_entity, img_w, img_h, crop, base_dir);
            let _ = tx.send(Self::err_response(
                request_id,
                "screenshots are only supported on macOS",
            ));
            if let Some(w) = wake {
                w();
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn finish(
        tx: &Sender<CaptureScreenshotResponse>,
        wake: &Option<WakeFn>,
        response: CaptureScreenshotResponse,
    ) {
        let _ = tx.send(response);
        if let Some(w) = wake {
            w();
        }
    }

    #[cfg(target_os = "macos")]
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

    #[cfg(target_os = "macos")]
    fn encode_and_save(
        mut rgba: image::RgbaImage,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        dir: PathBuf,
    ) -> CaptureScreenshotResponse {
        if let Some(c) = crop {
            rgba = image::imageops::crop_imm(&rgba, c.x, c.y, c.w, c.h).to_image();
        }
        if rgba.width() == 0 || rgba.height() == 0 {
            return Self::err_response(request_id, "crop region is empty");
        }
        if let Err(e) = crate::driver::fs::CaptureFsIo::create_dir_all(&dir) {
            return Self::err_response(request_id, format!("cannot create {}: {e}", dir.display()));
        }
        let rid: String = request_id[..8].iter().map(|b| format!("{b:02x}")).collect();
        let path = dir.join(format!(
            "vmux-{}-{rid}.png",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        ));
        if let Err(e) = rgba.save(&path) {
            return Self::err_response(request_id, format!("cannot save screenshot: {e}"));
        }
        match Self::encode_downscaled_png(&rgba, Self::MAX_INLINE_EDGE) {
            Ok((png, width, height)) => CaptureScreenshotResponse {
                request_id,
                result: Ok(CapturedScreenshot {
                    path,
                    png,
                    width,
                    height,
                }),
            },
            Err(e) => Self::err_response(request_id, e),
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::path::PathBuf;

    use bevy_ecs::prelude::Entity;
    use block2::RcBlock;
    use crossbeam_channel::Sender;
    use objc2::AllocAnyThread;
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    };
    use objc2_foundation::{NSError, NSOperatingSystemVersion, NSProcessInfo};
    use objc2_screen_capture_kit::{
        SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
    };

    use super::NativeScreenshot;
    use crate::screenshots::CaptureScreenshotResponse;
    use crate::{CropRect, WakeFn};

    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    impl NativeScreenshot {
        fn cgimage_to_rgba(image: &CGImage) -> Result<image::RgbaImage, String> {
            let width = CGImage::width(Some(image)) as u32;
            let height = CGImage::height(Some(image)) as u32;
            if width == 0 || height == 0 {
                return Err("captured image has zero dimension".into());
            }
            let bytes_per_row = width as usize * 4;
            let mut buf = vec![0u8; bytes_per_row * height as usize];
            let color_space =
                CGColorSpace::new_device_rgb().ok_or("failed to create color space")?;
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
            image::RgbaImage::from_raw(width, height, buf)
                .ok_or_else(|| "pixel buffer mismatch".into())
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
            }
            let capture_handler = RcBlock::new(move |image: *mut CGImage, _err: *mut NSError| {
                if image.is_null() {
                    Self::finish(
                        &tx,
                        &wake,
                        Self::err_response(request_id, "capture returned no image"),
                    );
                    return;
                }
                let image_ref = unsafe { &*image };
                let response = match Self::cgimage_to_rgba(image_ref) {
                    Ok(rgba) => Self::encode_and_save(rgba, crop, request_id, base_dir.clone()),
                    Err(e) => Self::err_response(request_id, e),
                };
                Self::finish(&tx, &wake, response);
            });
            unsafe {
                SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                    &filter,
                    &config,
                    Some(&*capture_handler),
                );
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub(super) fn capture_macos(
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
                Self::finish(
                    &tx,
                    &wake,
                    Self::err_response(request_id, "screenshot requires macOS 14 or later"),
                );
                return;
            }
            if !unsafe { CGPreflightScreenCaptureAccess() } {
                unsafe {
                    CGRequestScreenCaptureAccess();
                }
                Self::finish(
                    &tx,
                    &wake,
                    Self::err_response(request_id, Self::PERMISSION_MSG),
                );
                return;
            }
            let Some(window_id) = Self::window_number(window_entity) else {
                Self::finish(
                    &tx,
                    &wake,
                    Self::err_response(request_id, "cannot resolve native window"),
                );
                return;
            };
            let shareable_handler = RcBlock::new(
                move |content: *mut SCShareableContent, _err: *mut NSError| {
                    if content.is_null() {
                        Self::finish(
                            &tx,
                            &wake,
                            Self::err_response(request_id, "SCShareableContent unavailable"),
                        );
                        return;
                    }
                    let content = unsafe { &*content };
                    let windows = unsafe { content.windows() };
                    let Some(window) = windows
                        .iter()
                        .find(|w| unsafe { w.windowID() } == window_id)
                    else {
                        Self::finish(
                            &tx,
                            &wake,
                            Self::err_response(request_id, "vmux window not shareable"),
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
    }
}
