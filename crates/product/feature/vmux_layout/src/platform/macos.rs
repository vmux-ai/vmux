#[cfg(feature = "host")]
use std::mem::transmute;

#[cfg(feature = "host")]
use bevy_app::{App, Plugin, PostUpdate};
#[cfg(feature = "host")]
use bevy_ecs::prelude::*;
#[cfg(feature = "host")]
use bevy_ecs::system::{Commands, NonSendMarker};
#[cfg(feature = "host")]
use bevy_window::Window;
#[cfg(feature = "host")]
use bevy_winit::WINIT_WINDOWS;
#[cfg(feature = "host")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(feature = "host")]
use crate::host::window_buttons::{
    WindowButtonsApplied, WindowButtonsEffect, WindowButtonsProjectSet,
};

#[cfg(feature = "host")]
unsafe extern "C" {
    fn objc_msgSend(obj: *mut libc::c_void, sel: *const libc::c_void, ...) -> *mut libc::c_void;
    fn sel_registerName(name: *const libc::c_char) -> *const libc::c_void;
}

#[cfg(feature = "host")]
pub(crate) const DEFAULT_WINDOW_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 0.0];

#[cfg(feature = "host")]
pub(crate) const SUPPORTS_WINDOW_BUTTONS: bool = true;

#[cfg(all(ui, feature = "ui"))]
pub(crate) const USES_NATIVE_BOOKMARK_CONTEXT_MENU: bool = true;

#[cfg(feature = "host")]
pub(crate) struct PlatformWindowButtonsPlugin;

#[cfg(feature = "host")]
impl Plugin for PlatformWindowButtonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, apply_visibility.after(WindowButtonsProjectSet));
    }
}

#[cfg(feature = "host")]
fn apply_visibility(
    mut effects: PopulatedMessageReader<WindowButtonsEffect>,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
    _non_send: NonSendMarker,
) {
    for effect in effects.read() {
        if !windows.contains(effect.window) {
            continue;
        }
        let applied = WINIT_WINDOWS.with_borrow(|native_windows| {
            let Some(window) = native_windows.get_window(effect.window) else {
                return false;
            };
            let Ok(handle) = window.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return false;
            };
            unsafe {
                let send_no_args: unsafe extern "C" fn(
                    *mut libc::c_void,
                    *const libc::c_void,
                ) -> *mut libc::c_void = transmute(objc_msgSend as *const ());
                let send_u64: unsafe extern "C" fn(
                    *mut libc::c_void,
                    *const libc::c_void,
                    u64,
                ) -> *mut libc::c_void = transmute(objc_msgSend as *const ());
                let send_bool: unsafe extern "C" fn(
                    *mut libc::c_void,
                    *const libc::c_void,
                    libc::c_schar,
                ) = transmute(objc_msgSend as *const ());
                let window_sel = sel_registerName(c"window".as_ptr());
                let ns_window = send_no_args(appkit.ns_view.as_ptr(), window_sel);
                if ns_window.is_null() {
                    return false;
                }
                let hidden: libc::c_schar = if effect.visible { 0 } else { 1 };
                let button_sel = sel_registerName(c"standardWindowButton:".as_ptr());
                let hidden_sel = sel_registerName(c"setHidden:".as_ptr());
                for button_type in 0u64..=2 {
                    let button = send_u64(ns_window, button_sel, button_type);
                    if !button.is_null() {
                        send_bool(button, hidden_sel, hidden);
                    }
                }
            }
            true
        });
        if applied {
            commands.entity(effect.window).insert(WindowButtonsApplied {
                visible: effect.visible,
            });
        }
    }
}
