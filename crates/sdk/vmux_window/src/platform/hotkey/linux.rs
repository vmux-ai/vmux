use std::env;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::mem::transmute;
use std::process::{Command, id as process_id};
use std::ptr::null;

use super::linux_codec::{
    LinuxHotkeySpec, LinuxPortalBindCommand, LinuxPortalCommand, LinuxPortalSessionPath,
    X11LockMaskCombos,
};
use crate::hotkey::model::HotkeyChord;

pub(crate) const PRIMARY_MODIFIER_IS_SUPER: bool = false;

const RTLD_LAZY: c_int = 1;
const GRAB_MODE_ASYNC: c_int = 1;

type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type XCloseDisplayFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
type XKeysymToKeycodeFn = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;
type XGrabKeyFn =
    unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong, c_int, c_int, c_int) -> c_int;
type XUngrabKeyFn = unsafe extern "C" fn(*mut c_void, c_int, c_uint, c_ulong) -> c_int;
type XSyncFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

#[cfg_attr(target_env = "gnu", link(name = "dl"))]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

#[derive(Debug)]
struct X11HotkeyGrab {
    dl_handle: usize,
    display: usize,
    root_window: u64,
    keycode: i32,
    modifiers: u32,
    ungrab_fn: usize,
    sync_fn: usize,
    close_fn: usize,
}

impl TryFrom<&LinuxHotkeySpec> for X11HotkeyGrab {
    type Error = ();

    fn try_from(spec: &LinuxHotkeySpec) -> Result<Self, Self::Error> {
        let lib = unsafe { dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY) };
        if lib.is_null() {
            return Err(());
        }
        let open_sym = unsafe { dlsym(lib, c"XOpenDisplay".as_ptr()) };
        let close_sym = unsafe { dlsym(lib, c"XCloseDisplay".as_ptr()) };
        let root_sym = unsafe { dlsym(lib, c"XDefaultRootWindow".as_ptr()) };
        let keycode_sym = unsafe { dlsym(lib, c"XKeysymToKeycode".as_ptr()) };
        let grab_sym = unsafe { dlsym(lib, c"XGrabKey".as_ptr()) };
        let ungrab_sym = unsafe { dlsym(lib, c"XUngrabKey".as_ptr()) };
        let sync_sym = unsafe { dlsym(lib, c"XSync".as_ptr()) };
        if open_sym.is_null()
            || close_sym.is_null()
            || root_sym.is_null()
            || keycode_sym.is_null()
            || grab_sym.is_null()
            || ungrab_sym.is_null()
            || sync_sym.is_null()
        {
            unsafe { dlclose(lib) };
            return Err(());
        }
        let open_display = unsafe { transmute::<*mut c_void, XOpenDisplayFn>(open_sym) };
        let close_display = unsafe { transmute::<*mut c_void, XCloseDisplayFn>(close_sym) };
        let default_root = unsafe { transmute::<*mut c_void, XDefaultRootWindowFn>(root_sym) };
        let keysym_to_keycode =
            unsafe { transmute::<*mut c_void, XKeysymToKeycodeFn>(keycode_sym) };
        let grab_key = unsafe { transmute::<*mut c_void, XGrabKeyFn>(grab_sym) };
        let sync = unsafe { transmute::<*mut c_void, XSyncFn>(sync_sym) };

        let dpy = unsafe { open_display(null()) };
        if dpy.is_null() {
            unsafe { dlclose(lib) };
            return Err(());
        }
        let root = unsafe { default_root(dpy) };
        let keycode = unsafe { keysym_to_keycode(dpy, spec.x11_keysym as c_ulong) } as i32;
        if keycode == 0 {
            unsafe {
                close_display(dpy);
                dlclose(lib);
            }
            return Err(());
        }
        for mask in X11LockMaskCombos::from(spec.x11_modifiers).0 {
            unsafe {
                grab_key(
                    dpy,
                    keycode,
                    mask,
                    root,
                    0,
                    GRAB_MODE_ASYNC,
                    GRAB_MODE_ASYNC,
                );
            }
        }
        unsafe { sync(dpy, 0) };
        Ok(Self {
            dl_handle: lib as usize,
            display: dpy as usize,
            root_window: root as u64,
            keycode,
            modifiers: spec.x11_modifiers,
            ungrab_fn: ungrab_sym as usize,
            sync_fn: sync_sym as usize,
            close_fn: close_sym as usize,
        })
    }
}

#[derive(Debug)]
enum LinuxHotkeyHandle {
    X11(X11HotkeyGrab),
    Portal { session_path: String },
}

#[derive(Debug)]
pub(crate) struct NativeHotkeyHandle(LinuxHotkeyHandle);

impl TryFrom<(HotkeyChord, u32)> for NativeHotkeyHandle {
    type Error = String;

    fn try_from((chord, id): (HotkeyChord, u32)) -> Result<Self, Self::Error> {
        let mut has_wayland = false;
        let mut has_x11 = false;
        for (key, value) in env::vars_os() {
            if key == "WAYLAND_DISPLAY" && !value.is_empty() {
                has_wayland = true;
            } else if key == "DISPLAY" && !value.is_empty() {
                has_x11 = true;
            }
        }
        if !has_wayland && !has_x11 {
            return Err(
                "no Linux display session (WAYLAND_DISPLAY and DISPLAY are unset)".to_string(),
            );
        }

        let spec = LinuxHotkeySpec::from(chord);

        if has_x11 && let Ok(grab) = X11HotkeyGrab::try_from(&spec) {
            return Ok(Self(LinuxHotkeyHandle::X11(grab)));
        }

        if has_wayland {
            let pid = process_id();
            let req_token = format!("vmux_hk_req_{pid}_{id}");
            let session_token = format!("vmux_hk_sess_{pid}_{id}");
            let create = LinuxPortalCommand::from((req_token.as_str(), session_token.as_str()));
            if let Ok(output) = Command::new(&create.program).args(&create.args).output()
                && output.status.success()
                && let Ok(session_path) = LinuxPortalSessionPath::try_from((
                    String::from_utf8_lossy(&output.stdout).as_ref(),
                    session_token.as_str(),
                ))
            {
                let shortcut_id = format!("vmux_{id}");
                let bind_token = format!("vmux_hk_bind_{pid}_{id}");
                let bind = LinuxPortalBindCommand::from((
                    session_path.0.as_str(),
                    shortcut_id.as_str(),
                    spec.xdg_trigger.as_str(),
                    bind_token.as_str(),
                ))
                .0;
                let _ = Command::new(&bind.program).args(&bind.args).output();
                return Ok(Self(LinuxHotkeyHandle::Portal {
                    session_path: session_path.0,
                }));
            }
        }

        Err(format!(
            "failed to register Linux global hotkey `{}` via X11 or XDG GlobalShortcuts portal",
            spec.xdg_trigger
        ))
    }
}

impl Drop for NativeHotkeyHandle {
    fn drop(&mut self) {
        match &mut self.0 {
            LinuxHotkeyHandle::X11(grab) => {
                if grab.display != 0 {
                    let ungrab = unsafe {
                        transmute::<*mut c_void, XUngrabKeyFn>(grab.ungrab_fn as *mut c_void)
                    };
                    let sync =
                        unsafe { transmute::<*mut c_void, XSyncFn>(grab.sync_fn as *mut c_void) };
                    let close = unsafe {
                        transmute::<*mut c_void, XCloseDisplayFn>(grab.close_fn as *mut c_void)
                    };
                    let dpy = grab.display as *mut c_void;
                    for mask in X11LockMaskCombos::from(grab.modifiers).0 {
                        unsafe { ungrab(dpy, grab.keycode, mask, grab.root_window as c_ulong) };
                    }
                    unsafe {
                        sync(dpy, 0);
                        close(dpy);
                    }
                    grab.display = 0;
                }
                if grab.dl_handle != 0 {
                    unsafe { dlclose(grab.dl_handle as *mut c_void) };
                    grab.dl_handle = 0;
                }
            }
            LinuxHotkeyHandle::Portal { session_path } => {
                if !session_path.is_empty() {
                    let _ = Command::new("gdbus")
                        .args([
                            "call",
                            "--session",
                            "--dest",
                            "org.freedesktop.portal.Desktop",
                            "--object-path",
                            session_path.as_str(),
                            "--method",
                            "org.freedesktop.portal.Session.Close",
                        ])
                        .output();
                    session_path.clear();
                }
            }
        }
    }
}
