use std::cell::RefCell;
use std::sync::OnceLock;

use cef::{BrowserHost, ImplBrowserHost};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{ClassType, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSPanel, NSView,
    NSWindow, NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

extern "C" fn can_become_key_window(_: *const AnyObject, _: Sel) -> Bool {
    Bool::YES
}

extern "C" fn can_become_main_window(_: *const AnyObject, _: Sel) -> Bool {
    Bool::NO
}

fn floating_surface_panel_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        if let Some(existing) = AnyClass::get(c"VmuxFloatingSurfacePanel") {
            return existing;
        }
        let mut builder = ClassBuilder::new(c"VmuxFloatingSurfacePanel", NSPanel::class())
            .expect("register VmuxFloatingSurfacePanel");
        unsafe {
            builder.add_method(
                sel!(canBecomeKeyWindow),
                can_become_key_window as extern "C" fn(*const AnyObject, Sel) -> Bool,
            );
            builder.add_method(
                sel!(canBecomeMainWindow),
                can_become_main_window as extern "C" fn(*const AnyObject, Sel) -> Bool,
            );
        }
        builder.register()
    })
}

fn create_floating_panel(
    parent_window: &NSWindow,
    _mtm: MainThreadMarker,
    width: f64,
    height: f64,
) -> Retained<NSPanel> {
    let panel_class = floating_surface_panel_class();
    let window: Retained<NSPanel> = unsafe {
        let this: Allocated<NSPanel> = msg_send![panel_class, alloc];
        msg_send![
            this,
            initWithContentRect: NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(width, height),
            ),
            styleMask: NSWindowStyleMask::Borderless
                | NSWindowStyleMask::NonactivatingPanel,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    window.setFloatingPanel(false);
    window.setBecomesKeyOnlyIfNeeded(false);
    window.setMovableByWindowBackground(false);
    window.setHidesOnDeactivate(true);
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    unsafe { window.setReleasedWhenClosed(false) };
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Transient,
    );
    if let Some(content) = window.contentView() {
        content.setWantsLayer(true);
    }
    unsafe { parent_window.addChildWindow_ordered(&window, NSWindowOrderingMode::Above) };
    window
}

fn attach_cef_view_to_child_window(child: &NSPanel, cef_view: &NSView) {
    let Some(content) = child.contentView() else {
        return;
    };
    if !cef_view.isDescendantOf(&content) {
        cef_view.removeFromSuperview();
        content.addSubview(cef_view);
    }
    let bounds = content.bounds();
    cef_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let f = cef_view.frame();
    if (f.origin.x - bounds.origin.x).abs() > 0.5
        || (f.origin.y - bounds.origin.y).abs() > 0.5
        || (f.size.width - bounds.size.width).abs() > 0.5
        || (f.size.height - bounds.size.height).abs() > 0.5
    {
        cef_view.setFrame(bounds);
    }
}

pub(crate) fn host_in_child_window(
    host: &BrowserHost,
    child_window: &RefCell<Option<Retained<NSPanel>>>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let handle = host.window_handle();
    if handle.is_null() {
        return false;
    }
    let cef_view: &NSView = unsafe { &*handle.cast::<NSView>() };
    let existing = child_window.borrow().clone();
    let parent_window = match existing.as_ref() {
        Some(child) => child.parentWindow(),
        None => cef_view.window(),
    };
    let Some(parent_window) = parent_window else {
        return false;
    };
    let child = match existing {
        Some(window) => window,
        None => {
            let window = create_floating_panel(&parent_window, mtm, width, height);
            *child_window.borrow_mut() = Some(window.clone());
            window
        }
    };
    let parent_frame = parent_window.frame();
    let content_height = parent_window
        .contentView()
        .map(|view| view.frame().size.height)
        .unwrap_or(parent_frame.size.height);
    let origin = NSPoint::new(
        parent_frame.origin.x + x,
        parent_frame.origin.y + (content_height - y - height),
    );
    let target_frame = NSRect::new(origin, NSSize::new(width, height));
    let current = child.frame();
    let moved = (current.origin.x - target_frame.origin.x).abs() > 0.5
        || (current.origin.y - target_frame.origin.y).abs() > 0.5
        || (current.size.width - target_frame.size.width).abs() > 0.5
        || (current.size.height - target_frame.size.height).abs() > 0.5;
    if moved {
        child.setFrame_display(target_frame, true);
    }
    attach_cef_view_to_child_window(&child, cef_view);
    true
}

pub(crate) fn ensure_child_window_key(child_window: &RefCell<Option<Retained<NSPanel>>>) -> bool {
    let Some(child) = child_window.borrow().clone() else {
        return false;
    };
    let active =
        MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive());
    if !active || !child.isVisible() || child.isKeyWindow() {
        return false;
    }
    child.makeKeyWindow();
    true
}

pub(crate) fn hide_child_window(child_window: &RefCell<Option<Retained<NSPanel>>>) -> bool {
    let Some(child) = child_window.borrow().clone() else {
        return false;
    };
    if !child.isVisible() {
        return false;
    }
    if let Some(parent) = child.parentWindow() {
        parent.makeKeyWindow();
    }
    child.orderOut(None);
    true
}
