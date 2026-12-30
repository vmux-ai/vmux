use bevy_ecs::prelude::Entity;
use bevy_winit::WINIT_WINDOWS;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApp, NSApplicationActivationPolicy, NSImage,
    NSNormalWindowLevel, NSScreen, NSView, NSWindowCollectionBehavior, NSWindowOrderingMode,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::window_interaction::WindowFrame;
use crate::platform::{
    DesktopEnvConfig, MediaPermissionPromptOutcome, MediaPermissionPromptRequest, WindowFocused,
};

pub(super) struct MacWindow(pub(super) Entity);

impl From<MacWindow> for bool {
    fn from(mac_window: MacWindow) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let Some(winit_window) = winit_windows.get_window(mac_window.0) else {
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

impl From<Entity> for WindowFocused {
    fn from(window_entity: Entity) -> Self {
        if DesktopEnvConfig::from(()).background {
            return Self(bool::from(MacWindow(window_entity)));
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(false);
        };
        let focused = WINIT_WINDOWS.with_borrow(|winit_windows| {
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
        });
        Self(focused)
    }
}

impl From<MediaPermissionPromptRequest<'_>> for MediaPermissionPromptOutcome {
    fn from(request: MediaPermissionPromptRequest<'_>) -> Self {
        let Some(mtm) = MainThreadMarker::new() else {
            return Self(None);
        };
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(request.title));
        alert.setInformativeText(&NSString::from_str(request.description));
        if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(request.symbol),
            None,
        ) {
            unsafe { alert.setIcon(Some(&icon)) };
        }
        alert.addButtonWithTitle(&NSString::from_str(request.allow_label));
        alert.addButtonWithTitle(&NSString::from_str(request.block_label));
        Self(Some(alert.runModal() == NSAlertFirstButtonReturn))
    }
}
