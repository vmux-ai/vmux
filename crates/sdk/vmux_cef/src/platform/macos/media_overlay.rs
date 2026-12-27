use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr;

use cef::{BrowserHost, ImplBrowserHost};
#[cfg(feature = "native-video-overlay")]
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
#[cfg(feature = "native-video-overlay")]
use objc2_app_kit::NSAutoresizingMaskOptions;
use objc2_app_kit::{NSColor, NSView};
#[cfg(feature = "native-video-overlay")]
use objc2_av_foundation::AVPlayer;
#[cfg(feature = "native-video-overlay")]
use objc2_av_kit::AVPlayerView;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
#[cfg(feature = "native-video-overlay")]
use objc2_foundation::{NSString, NSURL};
use objc2_quartz_core::CALayer;

#[cfg(feature = "native-video-overlay")]
pub(crate) struct MediaOverlay {
    view: Retained<AVPlayerView>,
    player: Retained<AVPlayer>,
    path: String,
}

#[cfg(feature = "native-video-overlay")]
pub(crate) fn upsert_media_overlay(
    host: &BrowserHost,
    slot: &RefCell<Option<MediaOverlay>>,
    file_path: &str,
    rect: Option<(f32, f32, f32, f32)>,
) {
    if let Some(overlay) = slot.borrow().as_ref()
        && overlay.path == file_path
    {
        if let Some(rect) = rect {
            position_overlay(host, &overlay.view, rect);
        }
        return;
    }
    detach_media_overlay(slot);
    if let Some(overlay) = build_media_overlay(host, file_path, rect) {
        *slot.borrow_mut() = Some(overlay);
    }
}

#[cfg(feature = "native-video-overlay")]
pub(crate) fn detach_media_overlay(slot: &RefCell<Option<MediaOverlay>>) {
    if let Some(overlay) = slot.borrow_mut().take() {
        let view: &NSView = &overlay.view;
        view.removeFromSuperview();
        unsafe { overlay.player.pause() };
    }
}

#[cfg(feature = "native-video-overlay")]
fn overlay_frame(cef_view: &NSView, rect: Option<(f32, f32, f32, f32)>) -> NSRect {
    let Some((x, y, w, h)) = rect else {
        return cef_view.bounds();
    };
    let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
    let oy = if cef_view.isFlipped() {
        y
    } else {
        cef_view.bounds().size.height - y - h
    };
    NSRect::new(NSPoint::new(x, oy), NSSize::new(w, h))
}

#[cfg(feature = "native-video-overlay")]
fn position_overlay(host: &BrowserHost, view: &AVPlayerView, rect: (f32, f32, f32, f32)) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let cef_view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let nsview: &NSView = view;
    nsview.setFrame(overlay_frame(cef_view, Some(rect)));
}

#[cfg(feature = "native-video-overlay")]
fn build_media_overlay(
    host: &BrowserHost,
    file_path: &str,
    rect: Option<(f32, f32, f32, f32)>,
) -> Option<MediaOverlay> {
    let mtm = MainThreadMarker::new()?;
    let handle = host.window_handle();
    if handle.is_null() {
        return None;
    }
    let cef_view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let url = NSURL::fileURLWithPath(&NSString::from_str(file_path));
    let player = unsafe { AVPlayer::playerWithURL(&url, mtm) };
    let player_view = unsafe { AVPlayerView::new(mtm) };
    unsafe { player_view.setPlayer(Some(&player)) };
    let view: &NSView = &player_view;
    view.setFrame(overlay_frame(cef_view, rect));
    if rect.is_none() {
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
    }
    cef_view.addSubview(view);
    unsafe { player.play() };
    Some(MediaOverlay {
        view: player_view,
        player,
        path: file_path.to_string(),
    })
}

fn cgimage_from_premultiplied_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Option<CFRetained<CGImage>> {
    let (w, h) = (width as usize, height as usize);
    let bytes_per_row = w * 4;
    if w == 0 || h == 0 || rgba.len() < bytes_per_row * h {
        return None;
    }
    let mut buf = rgba.to_vec();
    let color_space = CGColorSpace::new_device_rgb()?;
    let ctx = unsafe {
        CGBitmapContextCreate(
            buf.as_mut_ptr() as *mut c_void,
            w,
            h,
            8,
            bytes_per_row,
            Some(&color_space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    let img = CGBitmapContextCreateImage(Some(&ctx));
    drop(ctx);
    img
}

pub(crate) fn set_agent_badge(
    host: &BrowserHost,
    agent_badge: &RefCell<Option<Retained<CALayer>>>,
    agent_badge_img: &RefCell<Option<(u8, CFRetained<CGImage>)>>,
    last_badge: &Cell<Option<(u8, i32, i32, i32)>>,
    scale: f32,
    badge: Option<(&[u8], u32, u32, [f32; 3], u8)>,
) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else {
        return;
    };

    let Some((rgba, img_w, img_h, brand, tag)) = badge else {
        if last_badge.get().is_some() {
            if let Some(b) = agent_badge.borrow_mut().take() {
                b.removeFromSuperlayer();
            }
            *agent_badge_img.borrow_mut() = None;
            last_badge.set(None);
        }
        return;
    };

    let bounds = layer.bounds();
    let key = (
        tag,
        bounds.size.width.round() as i32,
        bounds.size.height.round() as i32,
        (scale * 100.0).round() as i32,
    );
    if last_badge.get() == Some(key) && agent_badge.borrow().is_some() {
        return;
    }
    last_badge.set(Some(key));

    let need_img = !matches!(&*agent_badge_img.borrow(), Some((t, _)) if *t == tag);
    if need_img {
        let Some(cg) = cgimage_from_premultiplied_rgba(rgba, img_w, img_h) else {
            return;
        };
        *agent_badge_img.borrow_mut() = Some((tag, cg));
    }
    let img = agent_badge_img.borrow();
    let Some((_, cg)) = img.as_ref() else {
        return;
    };

    let s = (scale as f64).max(1.0e-6);
    let size = 24.0_f64.min(bounds.size.width.min(bounds.size.height) * 0.5);
    let inset = 8.0 / s;
    let frame = NSRect::new(
        NSPoint::new(
            bounds.size.width - size - inset,
            bounds.size.height - size - inset,
        ),
        NSSize::new(size, size),
    );

    let existing = agent_badge.borrow().clone();
    let badge_layer = match existing {
        Some(b) => b,
        None => {
            let b = CALayer::new();
            b.setZPosition(2.0);
            b.setMasksToBounds(true);
            *agent_badge.borrow_mut() = Some(b.clone());
            b
        }
    };
    badge_layer.setFrame(frame);
    badge_layer.setCornerRadius(size / 2.0);
    let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
        brand[0].clamp(0.0, 1.0) as f64,
        brand[1].clamp(0.0, 1.0) as f64,
        brand[2].clamp(0.0, 1.0) as f64,
        1.0,
    );
    badge_layer.setBackgroundColor(Some(&bg.CGColor()));
    badge_layer.setBorderWidth(1.5 / s);
    let white = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 1.0);
    badge_layer.setBorderColor(Some(&white.CGColor()));
    let cg_ref: &CGImage = cg;
    let cg_obj: &AnyObject = unsafe { &*ptr::from_ref(cg_ref).cast() };
    unsafe { badge_layer.setContents(Some(cg_obj)) };
    layer.addSublayer(&badge_layer);
}
