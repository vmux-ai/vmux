use bevy::prelude::Entity;
use bevy::winit::WINIT_WINDOWS;
use objc2_app_kit::{
    NSApp, NSApplicationActivationPolicy, NSNormalWindowLevel, NSScreen, NSView,
    NSWindowCollectionBehavior, NSWindowOrderingMode,
};
use objc2_foundation::NSPoint;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(crate) struct BackgroundWindow;

impl BackgroundWindow {
    pub(crate) fn enabled() -> bool {
        matches!(
            std::env::var("VMUX_BACKGROUND").ok().as_deref(),
            Some("1") | Some("true") | Some("yes")
        )
    }

    pub(crate) fn configure_app() {
        if !Self::enabled() {
            return;
        }
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            NSApp(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
    }

    pub(crate) fn order_behind_normal(window_entity: Entity) -> bool {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return false;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let Some(winit_window) = winit_windows.get_window(window_entity) else {
                return false;
            };
            let Ok(handle) = winit_window.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return false;
            };
            let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
            let Some(window) = view.window() else {
                return false;
            };
            let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle;
            let app = NSApp(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            app.unhideWithoutActivation();
            window.orderOut(None);
            let screens = NSScreen::screens(mtm);
            if screens.count() > 1 {
                let target_screen = screens.objectAtIndex(1);
                let visible_frame = target_screen.visibleFrame();
                let size = window.frame().size;
                let origin = NSPoint::new(
                    visible_frame.origin.x + (visible_frame.size.width - size.width).max(0.0),
                    visible_frame.origin.y + (visible_frame.size.height - size.height) * 0.5,
                );
                window.setFrameOrigin(origin);
            }
            window.setHidesOnDeactivate(false);
            window.setCanHide(false);
            window.setCollectionBehavior(behavior);
            window.setLevel(NSNormalWindowLevel - 1);
            window.setIgnoresMouseEvents(true);
            window.orderFrontRegardless();
            let parent_num = window.windowNumber();
            if let Some(children) = window.childWindows() {
                for child in children {
                    child.setHidesOnDeactivate(false);
                    child.setCanHide(false);
                    child.setCollectionBehavior(behavior);
                    child.setLevel(NSNormalWindowLevel - 1);
                    child.setIgnoresMouseEvents(true);
                    child.setFrame_display(window.frame(), false);
                    child.orderWindow_relativeTo(NSWindowOrderingMode::Below, parent_num);
                }
            }
            window.isVisible() && window.isOnActiveSpace()
        })
    }
}
