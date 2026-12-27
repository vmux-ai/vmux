use cef::{BrowserHost, ImplBrowserHost};
use objc2::ClassType;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSView, NSWindow, NSWindowOrderingMode};
use std::ptr;

use super::appearance;
use super::surface::{PlatformSurfaceState, detach_media_overlay};

pub(crate) fn windowed_view_state(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    windowed: bool,
    cache_hidden: bool,
) -> Option<String> {
    if !windowed {
        return None;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return Some("handle=null".into());
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let target = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
        .unwrap_or(view);
    let frame = target.frame();
    let bounds = target.bounds();
    let z = target.layer().map(|layer| layer.zPosition());
    let window = target.window();
    let window_state = window
        .as_ref()
        .map(|window| {
            format!(
                "ptr={:p},visible={},key={},main={}",
                &**window,
                window.isVisible(),
                window.isKeyWindow(),
                window.isMainWindow()
            )
        })
        .unwrap_or_else(|| "none".into());
    let parent = unsafe { target.superview() };
    let mut sibling_state = String::new();
    let parent_state = parent
        .as_ref()
        .map(|parent| {
            let subviews = parent.subviews();
            for index in 0..subviews.count() {
                let sibling = subviews.objectAtIndex(index);
                let sibling_z = sibling.layer().map(|layer| layer.zPosition());
                sibling_state.push_str(&format!(
                    " {index}:{:p}:hidden={}:z={sibling_z:?}",
                    &*sibling,
                    sibling.isHidden()
                ));
            }
            format!(
                "ptr={:p},hidden={},flipped={},subviews={}",
                &**parent,
                parent.isHidden(),
                parent.isFlipped(),
                subviews.count()
            )
        })
        .unwrap_or_else(|| "none".into());
    Some(format!(
        "cache_hidden={cache_hidden},view={:p},target={:p},hidden={},frame={:?},bounds={:?},z={z:?},window=[{window_state}],parent=[{parent_state}],siblings=[{sibling_state}]",
        view,
        target,
        target.isHidden(),
        frame,
        bounds
    ))
}

pub(crate) fn raise_windowed_to_front(host: &BrowserHost, state: &PlatformSurfaceState) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let target = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
        .unwrap_or(view);
    let Some(parent) = (unsafe { target.superview() }) else {
        return;
    };
    if view_is_frontmost_subview(&parent, target) {
        return;
    }
    parent.addSubview_positioned_relativeTo(target, NSWindowOrderingMode::Above, None);
}

pub(crate) fn set_windowed_z_position(host: &BrowserHost, state: &PlatformSurfaceState, z: f64) {
    if state.last_z_position.get() == Some(z) {
        return;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let target = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
        .unwrap_or(view);
    target.setWantsLayer(true);
    if let Some(layer) = target.layer() {
        layer.setZPosition(z);
        state.last_z_position.set(Some(z));
    }
}

pub(crate) fn lower_windowed_to_back(host: &BrowserHost, state: &PlatformSurfaceState) {
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let target = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
        .unwrap_or(view);
    let Some(parent) = (unsafe { target.superview() }) else {
        return;
    };
    parent.addSubview_positioned_relativeTo(target, NSWindowOrderingMode::Below, None);
}

pub(crate) fn nudge_windowed_repaint(host: &BrowserHost, state: &PlatformSurfaceState) -> bool {
    let handle = host.window_handle();
    if handle.is_null() {
        return false;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    appearance::refresh_windowed_transparency(state, view);
    host.was_resized();
    state.last_frame.set(None);
    true
}

pub(crate) fn windowed_view_matches_window(host: &BrowserHost, expected: isize) -> bool {
    if expected == 0 {
        return false;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return false;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let Some(mut window) = view.window() else {
        return false;
    };
    for _ in 0..8 {
        if (&*window as *const NSWindow) as isize == expected {
            return true;
        }
        let Some(parent) = window.parentWindow() else {
            return false;
        };
        window = parent;
    }
    false
}

pub(crate) fn try_raise_windowed_to_front(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
) -> bool {
    let handle = host.window_handle();
    if handle.is_null() {
        return false;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let target = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
        .unwrap_or(view);
    if target.window().is_none() {
        return false;
    }
    let Some(parent) = (unsafe { target.superview() }) else {
        return false;
    };
    if view_is_frontmost_subview(&parent, target) {
        return true;
    }
    parent.addSubview_positioned_relativeTo(target, NSWindowOrderingMode::Above, None);
    view_is_frontmost_subview(&parent, target)
}

pub(crate) fn cleanup_surface(host: &BrowserHost, state: &PlatformSurfaceState, windowed: bool) {
    autoreleasepool(|_| {
        detach_media_overlay(state);
        if let Some(child) = state.child_window.borrow_mut().take() {
            if let Some(parent) = child.parentWindow() {
                parent.removeChildWindow(&child);
            }
            child.orderOut(None);
            child.close();
        }
        if let Some(shield) = state.interaction_shield.borrow_mut().take() {
            shield.removeFromSuperview();
        }
        if let Some(glass) = &state.native_liquid_glass {
            glass.setContentView(None);
            glass.as_super().removeFromSuperview();
        }
        if windowed {
            let handle = host.window_handle();
            if !handle.is_null() {
                let view: &NSView = unsafe { &*handle.cast::<NSView>() };
                view.removeFromSuperview();
            }
        }
    });
}

fn view_is_frontmost_subview(parent: &NSView, view: &NSView) -> bool {
    let subviews = parent.subviews();
    let count = subviews.count();
    count > 0 && ptr::eq(&*subviews.objectAtIndex(count - 1), view)
}
