use cef::{BrowserHost, ImplBrowserHost};
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{ClassType, MainThreadMarker};
use objc2_app_kit::{
    NSColor, NSGlassEffectView, NSGlassEffectViewStyle, NSView, NSWindowOrderingMode,
};
use objc2_core_graphics::CGMutablePath;
use objc2_quartz_core::{CACornerMask, CALayer, CAShapeLayer, kCAFillRuleEvenOdd};
use std::ptr;

use super::surface::PlatformSurfaceState;

pub(crate) fn corner_cover_radius(
    all_corners: bool,
    radius: f64,
    width: f64,
    height: f64,
) -> Option<f64> {
    if !all_corners || radius <= 0.0 || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let clamped = radius.min(width * 0.5).min(height * 0.5);
    (clamped > 0.0).then_some(clamped)
}

pub(crate) fn create_native_liquid_glass(
    host: &BrowserHost,
) -> Option<Retained<NSGlassEffectView>> {
    AnyClass::get(c"NSGlassEffectView")?;
    let mtm = MainThreadMarker::new()?;
    let handle = host.window_handle();
    if handle.is_null() {
        return None;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let clear_color = NSColor::clearColor();
    make_view_tree_transparent(view, &clear_color);
    let parent = unsafe { view.superview() }?;
    let frame = view.frame();
    let hidden = view.isHidden();
    let glass = NSGlassEffectView::new(mtm);
    glass.setStyle(NSGlassEffectViewStyle::Clear);
    glass.setTintColor(Some(&NSColor::clearColor()));
    let glass_view: &NSView = glass.as_super();
    make_view_tree_transparent(glass_view, &clear_color);
    glass_view.setFrame(frame);
    glass_view.setHidden(hidden);
    parent.addSubview_positioned_relativeTo(glass_view, NSWindowOrderingMode::Above, Some(view));
    view.removeFromSuperview();
    glass.setContentView(Some(view));
    view.setFrame(glass_view.bounds());
    Some(glass)
}

pub(crate) fn refresh_windowed_transparency(state: &PlatformSurfaceState, view: &NSView) {
    if state.native_liquid_glass.is_none() {
        return;
    }
    let clear_color = NSColor::clearColor();
    make_view_tree_transparent(view, &clear_color);
    if let Some(glass_view) = state
        .native_liquid_glass
        .as_ref()
        .map(|glass| glass.as_super())
    {
        make_view_tree_transparent(glass_view, &clear_color);
    }
}

pub(crate) fn set_windowed_corner_cover(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    radius_px: f32,
    scale: f32,
    all_corners: bool,
    color_rgb: [f32; 3],
) {
    let s = (scale as f64).max(1.0e-6);
    let radius = (radius_px as f64 / s).max(0.0);
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let r = color_rgb[0].clamp(0.0, 1.0) as f64;
    let g = color_rgb[1].clamp(0.0, 1.0) as f64;
    let b = color_rgb[2].clamp(0.0, 1.0) as f64;
    let color_key = Some((
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    ));
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else {
        return;
    };
    let bounds = layer.bounds();
    let clamped_radius =
        corner_cover_radius(all_corners, radius, bounds.size.width, bounds.size.height);
    let want_cover = clamped_radius.is_some();
    let key = (
        clamped_radius.unwrap_or(0.0).round() as i32,
        all_corners,
        bounds.size.width.round() as i32,
        bounds.size.height.round() as i32,
        color_key,
    );
    if state.last_corner_cover.get() == Some(key)
        && state.corner_cover.borrow().is_some() == want_cover
    {
        return;
    }
    state.last_corner_cover.set(Some(key));
    let Some(clamped_radius) = clamped_radius else {
        if let Some(cover) = state.corner_cover.borrow_mut().take() {
            cover.removeFromSuperlayer();
        }
        return;
    };
    let existing = state.corner_cover.borrow().clone();
    let cover = match existing {
        Some(c) => c,
        None => {
            let c = CAShapeLayer::new();
            c.setZPosition(1.0);
            unsafe { c.setFillRule(kCAFillRuleEvenOdd) };
            *state.corner_cover.borrow_mut() = Some(c.clone());
            c
        }
    };
    cover.setFillColor(Some(&color.CGColor()));
    cover.setFrame(bounds);
    let path = CGMutablePath::new();
    unsafe {
        CGMutablePath::add_rect(Some(&path), ptr::null(), bounds);
        CGMutablePath::add_rounded_rect(
            Some(&path),
            ptr::null(),
            bounds,
            clamped_radius,
            clamped_radius,
        );
    }
    cover.setPath(Some(&path));
    layer.addSublayer(&cover);
}

pub(crate) fn set_windowed_corner_radius(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    radius_px: f32,
    scale: f32,
    all_corners: bool,
) {
    let s = (scale as f64).max(1.0e-6);
    let radius = (radius_px as f64 / s).max(0.0);
    if state.last_corner_radius.get() == Some(radius)
        && state.last_corner_radius_all_corners.get() == Some(all_corners)
    {
        return;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    state.last_corner_radius.set(Some(radius));
    state.last_corner_radius_all_corners.set(Some(all_corners));
    if let Some(glass) = &state.native_liquid_glass {
        apply_view_tree_corner_radius(glass.as_super(), radius, all_corners);
    }
    apply_view_tree_corner_radius(view, radius, all_corners);
}

pub(crate) fn set_windowed_focus_ring(
    host: &BrowserHost,
    state: &PlatformSurfaceState,
    width_px: f32,
    scale: f32,
    color_rgb: [f32; 3],
) {
    let s = (scale as f64).max(1.0e-6);
    let width = (width_px as f64 / s).max(0.0);
    let r = color_rgb[0].clamp(0.0, 1.0) as f64;
    let g = color_rgb[1].clamp(0.0, 1.0) as f64;
    let b = color_rgb[2].clamp(0.0, 1.0) as f64;
    let next = Some((width, r, g, b));
    if state.last_focus_ring.get() == next {
        return;
    }
    let handle = host.window_handle();
    if handle.is_null() {
        return;
    }
    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else {
        return;
    };
    state.last_focus_ring.set(next);
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
    layer.setBorderWidth(width);
    layer.setBorderColor(Some(&color.CGColor()));
}

fn make_view_tree_transparent(view: &NSView, clear_color: &NSColor) {
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        make_layer_tree_transparent(&layer, clear_color);
    }
    let subviews = view.subviews();
    for i in 0..subviews.count() {
        let child = subviews.objectAtIndex(i);
        make_view_tree_transparent(&child, clear_color);
    }
}

fn make_layer_tree_transparent(layer: &CALayer, clear_color: &NSColor) {
    layer.setOpaque(false);
    layer.setBackgroundColor(Some(&clear_color.CGColor()));
    let Some(sublayers) = (unsafe { layer.sublayers() }) else {
        return;
    };
    for i in 0..sublayers.count() {
        let child = sublayers.objectAtIndex(i);
        make_layer_tree_transparent(&child, clear_color);
    }
}

fn apply_view_tree_corner_radius(view: &NSView, radius: f64, all_corners: bool) {
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        let all = CACornerMask::LayerMinXMinYCorner
            | CACornerMask::LayerMaxXMinYCorner
            | CACornerMask::LayerMinXMaxYCorner
            | CACornerMask::LayerMaxXMaxYCorner;
        let bottom = CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner;
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
        layer.setMaskedCorners(if all_corners { all } else { bottom });
    }
}
