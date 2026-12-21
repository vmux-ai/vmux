use bevy::prelude::Entity;
use bevy::winit::WINIT_WINDOWS;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApp, NSApplicationActivationPolicy, NSImage,
    NSNormalWindowLevel, NSScreen, NSView, NSWindowCollectionBehavior, NSWindowOrderingMode,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::window::DesktopWindow;
use crate::window_interaction::WindowFrame;

pub(super) struct BackgroundWindow;

pub(super) trait BackgroundWindowOps {
    fn enabled() -> bool;

    fn configure_app();

    fn order_behind_normal(window_entity: Entity) -> bool;
}

impl BackgroundWindowOps for BackgroundWindow {
    fn enabled() -> bool {
        DesktopWindow::background_enabled_for(std::env::var("VMUX_BACKGROUND").ok().as_deref())
    }

    fn configure_app() {
        if !Self::enabled() {
            return;
        }
        if let Some(mtm) = MainThreadMarker::new() {
            NSApp(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
    }

    fn order_behind_normal(window_entity: Entity) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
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
                    child.orderWindow_relativeTo(NSWindowOrderingMode::Below, parent_num);
                }
            }
            window.isVisible() && window.isOnActiveSpace()
        })
    }
}

pub(super) struct MacWindow;

pub(super) trait MacWindowOps {
    fn app_is_frontmost() -> bool;

    fn ensure_key(window_entity: Entity) -> bool;

    fn prompt_media_permission(
        title: &str,
        description: &str,
        allow_label: &str,
        block_label: &str,
        symbol: &str,
    ) -> Option<bool>;
}

impl MacWindowOps for MacWindow {
    fn app_is_frontmost() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        NSApp(mtm).isActive()
    }

    fn ensure_key(window_entity: Entity) -> bool {
        if BackgroundWindow::enabled() {
            return BackgroundWindow::order_behind_normal(window_entity);
        }
        let Some(mtm) = MainThreadMarker::new() else {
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
            let app = NSApp(mtm);
            if app.isActive() && window.isKeyWindow() {
                return true;
            }
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            window.makeKeyAndOrderFront(None);
            false
        })
    }

    fn prompt_media_permission(
        title: &str,
        description: &str,
        allow_label: &str,
        block_label: &str,
        symbol: &str,
    ) -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(description));
        if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            None,
        ) {
            unsafe { alert.setIcon(Some(&icon)) };
        }
        alert.addButtonWithTitle(&NSString::from_str(allow_label));
        alert.addButtonWithTitle(&NSString::from_str(block_label));
        Some(alert.runModal() == NSAlertFirstButtonReturn)
    }
}

impl From<NSRect> for WindowFrame {
    fn from(rect: NSRect) -> Self {
        Self {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        }
    }
}

impl From<WindowFrame> for NSRect {
    fn from(frame: WindowFrame) -> Self {
        NSRect::new(
            NSPoint::new(frame.x, frame.y),
            NSSize::new(frame.width, frame.height),
        )
    }
}
