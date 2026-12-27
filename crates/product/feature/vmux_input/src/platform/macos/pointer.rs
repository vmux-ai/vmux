use bevy_ecs::prelude::{Entity, Query};
use bevy_window::prelude::Window;
use bevy_winit::WINIT_WINDOWS;
use objc2_app_kit::{NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::pointer::PointerState;

pub(super) struct MacosNativeWindows(pub(super) Vec<(Entity, isize)>);

impl From<&Query<'_, '_, (Entity, &Window, &PointerState)>> for MacosNativeWindows {
    fn from(windows: &Query<'_, '_, (Entity, &Window, &PointerState)>) -> Self {
        let mut handles = Vec::new();
        WINIT_WINDOWS.with_borrow(|native| {
            for (entity, _, _) in windows {
                let Some(window) = native.get_window(entity) else {
                    continue;
                };
                let Ok(handle) = window.window_handle() else {
                    continue;
                };
                let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                    continue;
                };
                let view: &NSView = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
                let Some(window) = view.window() else {
                    continue;
                };
                handles.push((entity, (&*window as *const NSWindow) as isize));
            }
        });
        Self(handles)
    }
}
