#[cfg(target_os = "macos")]
use core::ffi::c_void;
use std::fs;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
#[cfg(target_os = "macos")]
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSColor, NSView};
#[cfg(target_os = "macos")]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
};
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::Rgb;

pub(crate) struct TuiMonoFont(Option<FontVec>);

impl TuiMonoFont {
    pub(crate) fn load_system() -> Self {
        const CANDIDATES: &[&str] = &[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Monaco.ttf",
            "/Library/Fonts/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = fs::read(path)
                && let Ok(font) = FontVec::try_from_vec(bytes)
            {
                return Self(Some(font));
            }
        }
        Self(None)
    }

    pub(crate) fn cell_metrics(&self, scale: f32, px: f32) -> (usize, usize, i32) {
        if let Some(font) = &self.0 {
            let scaled = font.as_scaled(PxScale::from(px));
            let advance = scaled.h_advance(font.glyph_id('M')).ceil().max(6.0);
            let ascent = scaled.ascent().ceil();
            let descent = scaled.descent().abs().ceil();
            let line_gap = (px * 0.22).ceil();
            let cell_w = advance as usize;
            let cell_h = (ascent + descent + line_gap).max(px + 2.0) as usize;
            let baseline = (ascent + line_gap * 0.5).round() as i32;
            (cell_w, cell_h, baseline)
        } else {
            (
                (8.0 * scale).round() as usize,
                (16.0 * scale).round() as usize,
                (12.0 * scale).round() as i32,
            )
        }
    }

    pub(crate) fn outline(&self, ch: char, px: f32) -> Option<(i32, i32, usize, usize, Vec<u8>)> {
        let font = self.0.as_ref()?;
        let glyph = font.glyph_id(ch).with_scale(PxScale::from(px));
        let outlined = font.outline_glyph(glyph)?;
        let bounds = outlined.px_bounds();
        let w = (bounds.width().ceil() as usize).max(1);
        let h = (bounds.height().ceil() as usize).max(1);
        let mut alpha = vec![0u8; w * h];
        outlined.draw(|x, y, cov| {
            let ux = x as usize;
            let uy = y as usize;
            if ux < w && uy < h {
                alpha[uy * w + ux] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Some((
            bounds.min.x.round() as i32,
            bounds.min.y.round() as i32,
            w,
            h,
            alpha,
        ))
    }
}

pub(crate) struct TuiWindowPresenter;

impl TuiWindowPresenter {
    #[cfg(target_os = "macos")]
    pub(crate) fn present(
        &self,
        entity: bevy::prelude::Entity,
        width: usize,
        height: usize,
        scale: f64,
        bg: Rgb,
        pixels: &mut [u8],
    ) -> bool {
        if width == 0 || height == 0 || pixels.len() < width * height * 4 {
            return false;
        }
        let ns_view = bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
            let id = windows.entity_to_winit.get(&entity)?;
            let wrapper = windows.windows.get(id)?;
            let handle = wrapper.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
                _ => None,
            }
        });
        let Some(ns_view) = ns_view else {
            return false;
        };
        let Some(color_space) = CGColorSpace::new_device_rgb() else {
            return false;
        };
        let Some(ctx) = (unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast::<c_void>(),
                width,
                height,
                8,
                width * 4,
                Some(&color_space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }) else {
            return false;
        };
        let Some(image) = CGBitmapContextCreateImage(Some(&ctx)) else {
            return false;
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        content.setWantsLayer(true);
        let Some(layer) = content.layer() else {
            return false;
        };
        let bg_color = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(bg.0) / 255.0,
            f64::from(bg.1) / 255.0,
            f64::from(bg.2) / 255.0,
            1.0,
        );
        layer.setOpaque(true);
        layer.setContentsScale(scale);
        layer.setBackgroundColor(Some(&bg_color.CGColor()));
        let image_ref: &AnyObject = unsafe {
            &*(objc2_core_foundation::CFRetained::as_ptr(&image)
                .as_ptr()
                .cast::<AnyObject>())
        };
        unsafe {
            layer.setContents(Some(image_ref));
        }
        if let Some(window) = content.window() {
            window.setOpaque(true);
            window.setBackgroundColor(Some(&bg_color));
        }
        true
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn present(
        &self,
        _entity: bevy::prelude::Entity,
        _width: usize,
        _height: usize,
        _scale: f64,
        _bg: Rgb,
        _pixels: &mut [u8],
    ) -> bool {
        true
    }
}
