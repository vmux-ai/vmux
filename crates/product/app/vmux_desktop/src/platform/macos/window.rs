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

impl MacWindow {
    pub(super) fn order_behind_normal(self) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let Some(winit_window) = winit_windows.get_window(self.0) else {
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

    pub(super) fn ensure_key(self) -> bool {
        if DesktopEnvConfig::from(()).background {
            return self.order_behind_normal();
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let Some(winit_window) = winit_windows.get_window(self.0) else {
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
}

pub(super) struct MediaPermissionPrompt<'a> {
    pub(super) title: &'a str,
    pub(super) description: &'a str,
    pub(super) allow_label: &'a str,
    pub(super) block_label: &'a str,
    pub(super) symbol: &'a str,
}

impl MediaPermissionPrompt<'_> {
    pub(super) fn run_modal(self) -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(self.title));
        alert.setInformativeText(&NSString::from_str(self.description));
        if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(self.symbol),
            None,
        ) {
            unsafe { alert.setIcon(Some(&icon)) };
        }
        alert.addButtonWithTitle(&NSString::from_str(self.allow_label));
        alert.addButtonWithTitle(&NSString::from_str(self.block_label));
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

impl From<Entity> for WindowFocused {
    fn from(window_entity: Entity) -> Self {
        Self(MacWindow(window_entity).ensure_key())
    }
}

impl From<MediaPermissionPromptRequest<'_>> for MediaPermissionPromptOutcome {
    fn from(request: MediaPermissionPromptRequest<'_>) -> Self {
        Self(
            MediaPermissionPrompt {
                title: request.title,
                description: request.description,
                allow_label: request.allow_label,
                block_label: request.block_label,
                symbol: request.symbol,
            }
            .run_modal(),
        )
    }
}
