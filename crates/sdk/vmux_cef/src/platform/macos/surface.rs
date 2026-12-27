use std::cell::{Cell, RefCell};
use std::ptr;

use bevy_math::Vec2;
use cef::{BrowserHost, ImplBrowserHost, Rect, WindowInfo};
use objc2::rc::Retained;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSGlassEffectView, NSPanel, NSResponder, NSView};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CAShapeLayer};
use raw_window_handle::RawWindowHandle;

use super::appearance;
use super::child_window;
use super::media_overlay;

pub(crate) use super::window_ops::{
    cleanup_surface, lower_windowed_to_back, nudge_windowed_repaint, raise_windowed_to_front,
    set_windowed_z_position, try_raise_windowed_to_front, windowed_view_matches_window,
    windowed_view_state,
};
pub(crate) use appearance::{
    set_windowed_corner_cover, set_windowed_corner_radius, set_windowed_focus_ring,
};

#[derive(Default)]
pub struct PlatformSurfaceState {
    pub(super) native_liquid_glass: Option<Retained<NSGlassEffectView>>,
    pub(super) child_window: RefCell<Option<Retained<NSPanel>>>,
    pub(super) interaction_shield: RefCell<Option<Retained<NSView>>>,
    #[cfg(feature = "native-video-overlay")]
    media_overlay: RefCell<Option<media_overlay::MediaOverlay>>,
    pub(super) corner_cover: RefCell<Option<Retained<CAShapeLayer>>>,
    pub(super) last_corner_cover: Cell<Option<(i32, bool, i32, i32, Option<(u8, u8, u8)>)>>,
    agent_badge: RefCell<Option<Retained<CALayer>>>,
    agent_badge_img: RefCell<Option<(u8, CFRetained<CGImage>)>>,
    last_badge: Cell<Option<(u8, i32, i32, i32)>>,
    pub(super) last_frame: Cell<Option<(f64, f64, f64, f64)>>,
    pub(super) last_corner_radius: Cell<Option<f64>>,
    pub(super) last_corner_radius_all_corners: Cell<Option<bool>>,
    pub(super) last_focus_ring: Cell<Option<(f64, f64, f64, f64)>>,
    pub(super) last_z_position: Cell<Option<f64>>,
}

pub(crate) fn windowed_frame_should_apply(
    last_frame: Option<(f64, f64, f64, f64)>,
    target: (f64, f64, f64, f64),
    actual: (f64, f64, f64, f64),
) -> bool {
    if last_frame != Some(target) {
        return true;
    }
    const EPS: f64 = 1.0;
    (actual.0 - target.0).abs() > EPS
        || (actual.1 - target.1).abs() > EPS
        || (actual.2 - target.2).abs() > EPS
        || (actual.3 - target.3).abs() > EPS
}

pub(crate) fn browser_window_info(
    window_handle: Option<RawWindowHandle>,
    webview_size: Vec2,
    windowed: bool,
    shared_texture: bool,
) -> WindowInfo {
    let parent = match window_handle {
        Some(RawWindowHandle::AppKit(handle)) => handle.ns_view.as_ptr(),
        _ => ptr::null_mut(),
    };
    if windowed {
        WindowInfo::default().set_as_child(
            parent,
            &Rect {
                x: 0,
                y: 0,
                width: webview_size.x.max(1.0) as i32,
                height: webview_size.y.max(1.0) as i32,
            },
        )
    } else {
        WindowInfo {
            windowless_rendering_enabled: true as _,
            external_begin_frame_enabled: false as _,
            parent_view: parent,
            shared_texture_enabled: shared_texture as _,
            ..Default::default()
        }
    }
}

pub(crate) fn init_surface_state(
    host: &BrowserHost,
    windowed: bool,
    native_liquid_glass: bool,
) -> PlatformSurfaceState {
    if windowed {
        let handle = host.window_handle();
        if !handle.is_null() {
            let view: &NSView = unsafe { &*handle.cast::<NSView>() };
            view.setHidden(true);
        }
    }
    let glass = (windowed && native_liquid_glass)
        .then(|| appearance::create_native_liquid_glass(host))
        .flatten();
    PlatformSurfaceState {
        native_liquid_glass: glass,
        ..Default::default()
    }
}

pub(crate) fn windowed_view_ready(host: &BrowserHost, windowed: bool) -> bool {
    windowed && !host.window_handle().is_null()
}

pub(crate) fn windowed_has_native_focus(
    host: &BrowserHost,
    windowed: bool,
    allow_native_focus: bool,
) -> Option<bool> {
    if !windowed || !allow_native_focus {
        return None;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return Some(false);
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let Some(window) = view.window() else {
        return Some(false);
    };
    let Some(responder) = window.firstResponder() else {
        return Some(false);
    };
    let Some(responder_view) = responder.downcast_ref::<NSView>() else {
        return Some(false);
    };
    Some(ptr::eq(responder_view, view) || responder_view.isDescendantOf(view))
}

pub(crate) fn apply_windowed_focus(host: &BrowserHost, focused: bool) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    if let Some(window) = view.window() {
        let owns_focus = window.firstResponder().is_some_and(|responder| {
            responder
                .downcast_ref::<NSView>()
                .is_some_and(|responder_view| {
                    ptr::eq(responder_view, view) || responder_view.isDescendantOf(view)
                })
        });
        if focused && !owns_focus {
            let responder: &NSResponder = view;
            let _ = window.makeFirstResponder(Some(responder));
        } else if !focused && owns_focus {
            let _ = window.makeFirstResponder(None::<&NSResponder>);
        }
    }
}

pub(crate) fn attach_media_overlay(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    file_path: &str,
) {
    #[cfg(feature = "native-video-overlay")]
    media_overlay::upsert_media_overlay(host, &state.media_overlay, file_path, None);
    #[cfg(not(feature = "native-video-overlay"))]
    let _ = (host, state, file_path);
}

pub(crate) fn set_media_overlay(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    file_path: &str,
    rect: (f32, f32, f32, f32),
) {
    #[cfg(feature = "native-video-overlay")]
    media_overlay::upsert_media_overlay(host, &state.media_overlay, file_path, Some(rect));
    #[cfg(not(feature = "native-video-overlay"))]
    let _ = (host, state, file_path, rect);
}

pub(crate) fn detach_media_overlay(state: &PlatformSurfaceState) {
    #[cfg(feature = "native-video-overlay")]
    media_overlay::detach_media_overlay(&state.media_overlay);
    #[cfg(not(feature = "native-video-overlay"))]
    let _ = state;
}

pub(crate) fn set_agent_badge(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    scale: f32,
    badge: Option<(&[u8], u32, u32, [f32; 3], u8)>,
) {
    media_overlay::set_agent_badge(
        host,
        &state.agent_badge,
        &state.agent_badge_img,
        &state.last_badge,
        scale,
        badge,
    );
}

pub(crate) fn set_windowed_frame(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    left_px: f32,
    top_px: f32,
    w_px: f32,
    h_px: f32,
    scale: f32,
) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let s = (scale as f64).max(1.0e-6);
    let w = w_px as f64 / s;
    let h = h_px as f64 / s;
    let x = left_px as f64 / s;
    let glass_view = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super());
    let parent = glass_view
        .and_then(|glass_view| unsafe { glass_view.superview() })
        .or_else(|| unsafe { view.superview() });
    let flipped = parent.as_ref().is_some_and(|p| p.isFlipped());
    let y = if flipped {
        top_px as f64 / s
    } else {
        let parent_h = parent
            .as_ref()
            .map(|p| p.bounds().size.height)
            .unwrap_or(0.0);
        (parent_h - top_px as f64 / s - h).max(0.0)
    };
    let frame = (x, y, w, h);
    let actual = glass_view
        .map(|g| g.frame())
        .unwrap_or_else(|| view.frame());
    let actual_frame = (
        actual.origin.x,
        actual.origin.y,
        actual.size.width,
        actual.size.height,
    );
    appearance::refresh_windowed_transparency(state, view);
    if !windowed_frame_should_apply(state.last_frame.get(), frame, actual_frame) {
        return;
    }
    state.last_frame.set(Some(frame));
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
    if let Some(glass_view) = glass_view {
        glass_view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        glass_view.setFrame(rect);
        view.setFrame(glass_view.bounds());
    } else {
        view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        view.setFrame(rect);
    }
    appearance::refresh_windowed_transparency(state, view);
    host.was_resized();
}

pub(crate) fn set_windowed_hidden(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    hidden_cell: &Cell<bool>,
    hidden: bool,
) {
    if hidden_cell.get() == hidden {
        return;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    if let Some(glass) = &state.native_liquid_glass {
        glass.as_super().setHidden(hidden);
    }
    view.setHidden(hidden);
    hidden_cell.set(hidden);
    if let Some(child) = state.child_window.borrow().clone() {
        if hidden {
            child.orderOut(None);
        } else if !child.isVisible() {
            child.orderFront(None);
        }
    }
    host.was_hidden(hidden as _);
    if !hidden {
        host.was_resized();
    }
}

pub(crate) fn set_windowed_interactive(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    interactive: bool,
) {
    if interactive {
        if let Some(shield) = state.interaction_shield.borrow_mut().take() {
            shield.removeFromSuperview();
        }
        return;
    }
    if state.interaction_shield.borrow().is_some() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let shield = NSView::initWithFrame(NSView::alloc(mtm), view.bounds());
    shield.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    view.addSubview(&shield);
    *state.interaction_shield.borrow_mut() = Some(shield);
}

pub(crate) fn host_in_child_window(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> bool {
    child_window::host_in_child_window(host, &state.child_window, x, y, width, height)
}

pub(crate) fn ensure_child_window_key(state: &PlatformSurfaceState) -> bool {
    child_window::ensure_child_window_key(&state.child_window)
}

pub(crate) fn hide_child_window(state: &PlatformSurfaceState) -> bool {
    child_window::hide_child_window(&state.child_window)
}
