use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::mem::transmute;

use bevy::prelude::{Color, Entity};
use bevy::winit::WINIT_WINDOWS;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::LayoutPlatform;
use super::unix::Host as UnixHost;

unsafe extern "C" {
    fn objc_msgSend(obj: *mut libc::c_void, sel: *const libc::c_void, ...) -> *mut libc::c_void;
    fn sel_registerName(name: *const libc::c_char) -> *const libc::c_void;
}

pub(crate) struct Host;

impl LayoutPlatform for Host {
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)> {
        UnixHost::metadata_identity(metadata)
    }

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        UnixHost::apply_regular_read_flags(options);
    }

    fn try_lock_exclusive(file: &File) -> io::Result<bool> {
        UnixHost::try_lock_exclusive(file)
    }

    fn file_descriptor_id(file: &File) -> Option<String> {
        UnixHost::file_descriptor_id(file)
    }

    fn default_window_background() -> Color {
        Color::NONE
    }

    fn supports_window_buttons() -> bool {
        true
    }

    fn set_window_buttons_visible(window: Entity, visible: bool) -> bool {
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(window) else {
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
                let hidden: libc::c_schar = if visible { 0 } else { 1 };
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
        })
    }

    fn uses_native_bookmark_context_menu() -> bool {
        true
    }
}
