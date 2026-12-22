#[cfg(feature = "window")]
use core::ffi::c_void;
#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::path::Path;

#[cfg(feature = "window")]
use bevy::prelude::Entity;
#[cfg(feature = "window")]
use objc2::runtime::AnyObject;
#[cfg(feature = "window")]
use objc2_app_kit::{NSColor, NSView};
#[cfg(feature = "window")]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
};
#[cfg(feature = "window")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::TuiPlatform;
#[cfg(feature = "runtime")]
use super::unix::UnixPlatform;
#[cfg(feature = "window")]
use crate::Rgb;

pub(crate) struct Host;

impl TuiPlatform for Host {
    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool {
        UnixPlatform::prepare_preview_open(path, options)
    }

    #[cfg(feature = "runtime")]
    fn apply_pipe_open_flags(options: &mut OpenOptions) {
        UnixPlatform::apply_pipe_open_flags(options);
    }

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String> {
        UnixPlatform::login_shell()
    }

    #[cfg(feature = "window")]
    fn present_window(
        entity: Entity,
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
}
