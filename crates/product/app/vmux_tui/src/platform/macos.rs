#[cfg(feature = "window")]
use core::ffi::c_void;

#[cfg(feature = "window")]
use bevy_winit::WINIT_WINDOWS;
#[cfg(feature = "window")]
use objc2::runtime::AnyObject;
#[cfg(feature = "window")]
use objc2_app_kit::{NSColor, NSView};
#[cfg(feature = "window")]
use objc2_core_foundation::CFRetained;
#[cfg(feature = "window")]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
};
#[cfg(feature = "window")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(feature = "runtime")]
use vmux_path::BoundedSymlink;
#[cfg(feature = "runtime")]
use vmux_setting::ResolvedScheme;

#[cfg(feature = "runtime")]
use super::{HomeDir, PlistDarkStyle, SystemAppearanceScheme};
#[cfg(feature = "window")]
use super::{WindowPresentRequest, WindowPresented};

#[cfg(feature = "runtime")]
impl From<()> for SystemAppearanceScheme {
    fn from((): ()) -> Self {
        if Vec::<u8>::try_from(BoundedSymlink(
            (HomeDir::from(())
                .0
                .join("Library/Preferences/.GlobalPreferences.plist"))
            .as_ref(),
            1024 * 1024,
        ))
        .is_ok_and(|bytes| !PlistDarkStyle::from(bytes.as_slice()).0)
        {
            Self(ResolvedScheme::Light)
        } else {
            Self(ResolvedScheme::Dark)
        }
    }
}

#[cfg(feature = "window")]
impl From<WindowPresentRequest<'_>> for WindowPresented {
    fn from(request: WindowPresentRequest<'_>) -> Self {
        let WindowPresentRequest {
            entity,
            width,
            height,
            scale,
            bg,
            pixels,
        } = request;
        if width == 0 || height == 0 || pixels.len() < width * height * 4 {
            return Self(false);
        }
        let ns_view = WINIT_WINDOWS.with_borrow(|windows| {
            let id = windows.entity_to_winit.get(&entity)?;
            let wrapper = windows.windows.get(id)?;
            let handle = wrapper.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
                _ => None,
            }
        });
        let Some(ns_view) = ns_view else {
            return Self(false);
        };
        let Some(color_space) = CGColorSpace::new_device_rgb() else {
            return Self(false);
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
            return Self(false);
        };
        let Some(image) = CGBitmapContextCreateImage(Some(&ctx)) else {
            return Self(false);
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        content.setWantsLayer(true);
        let Some(layer) = content.layer() else {
            return Self(false);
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
        let image_ref: &AnyObject =
            unsafe { &*(CFRetained::as_ptr(&image).as_ptr().cast::<AnyObject>()) };
        unsafe {
            layer.setContents(Some(image_ref));
        }
        if let Some(window) = content.window() {
            window.setOpaque(true);
            window.setBackgroundColor(Some(&bg_color));
        }
        Self(true)
    }
}
