use std::io::Cursor;
use std::path::PathBuf;

use bevy_ecs::prelude::Entity;
use crossbeam_channel::Sender;

use crate::driver::fs::CaptureFsIo;
use crate::platform::{CapturePlatform, Host};
use crate::screenshots::{CaptureScreenshotResponse, CapturedScreenshot};
use crate::{CaptureSize, CropRect, WakeFn};

pub(crate) struct NativeScreenshot;

impl NativeScreenshot {
    #[allow(dead_code)]
    const MAX_INLINE_EDGE: u32 = 1568;

    pub(crate) fn err_response(
        request_id: [u8; 16],
        message: impl Into<String>,
    ) -> CaptureScreenshotResponse {
        CaptureScreenshotResponse {
            request_id,
            result: Err(message.into()),
        }
    }

    #[allow(dead_code)]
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
        &self,
        window_entity: Entity,
        img_w: u32,
        img_h: u32,
        crop: Option<CropRect>,
        request_id: [u8; 16],
        base_dir: PathBuf,
        tx: Sender<CaptureScreenshotResponse>,
        wake: Option<WakeFn>,
    ) {
        Host::capture_screenshot(
            window_entity,
            img_w,
            img_h,
            crop,
            request_id,
            base_dir,
            tx,
            wake,
        );
    }

    pub(crate) fn finish(
        tx: &Sender<CaptureScreenshotResponse>,
        wake: &Option<WakeFn>,
        response: CaptureScreenshotResponse,
    ) {
        let _ = tx.send(response);
        if let Some(w) = wake {
            w();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn encode_and_save(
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
        if let Err(e) = CaptureFsIo::create_dir_all(&dir) {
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
