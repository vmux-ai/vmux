use std::ffi::c_void;
use std::mem;
use std::ptr;

#[cfg(feature = "native")]
use bevy_ecs::entity::Entity;
#[cfg(feature = "native")]
use bevy_winit::WINIT_WINDOWS;
#[cfg(feature = "native")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::super::{BackdropOutcome, SystemAppearance};
use super::backdrop::{
    AppsUseLightTheme, ColorRef, DWMWA_CAPTION_COLOR, DwmAttributeCall, DwmBackdropPlan,
    DwmMargins, WindowsBuild,
};

const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
const PERSONALIZE_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0";
const APPS_USE_LIGHT_THEME_VALUE: &str = "AppsUseLightTheme\0";

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;

    fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const DwmMargins) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowPos(
        hwnd: isize,
        hwnd_insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        u_flags: u32,
    ) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(lp_version_information: *mut OsVersionInfoW) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: isize,
        lp_sub_key: *const u16,
        lp_value: *const u16,
        dw_flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct OsVersionInfoW {
    dw_os_version_info_size: u32,
    dw_major_version: u32,
    dw_minor_version: u32,
    dw_build_number: u32,
    dw_platform_id: u32,
    sz_csd_version: [u16; 128],
}

#[allow(dead_code)]
impl OsVersionInfoW {
    pub(super) fn current_build() -> WindowsBuild {
        let mut info = Self {
            dw_os_version_info_size: mem::size_of::<Self>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
        };
        let status = unsafe { RtlGetVersion(&mut info) };
        if status == 0 {
            WindowsBuild(info.dw_build_number)
        } else {
            WindowsBuild(0)
        }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct PersonalizeRegistry(isize);

#[allow(dead_code)]
impl PersonalizeRegistry {
    pub(super) const fn current_user() -> Self {
        Self(HKEY_CURRENT_USER)
    }

    pub(super) fn read_appearance(self) -> SystemAppearance {
        let subkey: Vec<u16> = PERSONALIZE_SUBKEY.encode_utf16().collect();
        let value_name: Vec<u16> = APPS_USE_LIGHT_THEME_VALUE.encode_utf16().collect();
        let mut value: u32 = 0;
        let mut size = mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                self.0,
                subkey.as_ptr(),
                value_name.as_ptr(),
                RRF_RT_REG_DWORD,
                ptr::null_mut(),
                (&raw mut value).cast::<c_void>(),
                &raw mut size,
            )
        };
        if status == 0 {
            SystemAppearance::from(AppsUseLightTheme(value))
        } else {
            SystemAppearance::Unknown
        }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct Win32Window(isize);

#[allow(dead_code)]
impl Win32Window {
    #[cfg(feature = "native")]
    pub(super) fn from_entity(window_entity: Entity) -> Option<Self> {
        WINIT_WINDOWS.with_borrow(|windows| {
            let window = windows.get_window(window_entity)?;
            let handle = HasWindowHandle::window_handle(&**window).ok()?;
            match handle.as_raw() {
                RawWindowHandle::Win32(win32) => Some(Self(win32.hwnd.get())),
                _ => None,
            }
        })
    }

    pub(super) const fn raw_hwnd(self) -> isize {
        self.0
    }

    pub(super) fn set_u32_attribute(self, call: DwmAttributeCall) -> bool {
        let value = call.value;
        let hr = unsafe {
            DwmSetWindowAttribute(
                self.0,
                call.attribute,
                (&raw const value).cast::<c_void>(),
                mem::size_of::<u32>() as u32,
            )
        };
        hr >= 0
    }

    pub(super) fn extend_frame(self, margins: DwmMargins) -> bool {
        let hr = unsafe { DwmExtendFrameIntoClientArea(self.0, &raw const margins) };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        unsafe {
            SetWindowPos(self.0, 0, 0, 0, 0, 0, flags);
        }
        hr >= 0
    }

    pub(super) fn apply_backdrop(
        self,
        plan: DwmBackdropPlan,
        fallback: ColorRef,
    ) -> BackdropOutcome {
        if self.0 == 0 {
            return BackdropOutcome::Unsupported;
        }
        if let Some(call) = plan.dark_mode {
            let _ = self.set_u32_attribute(call);
        }
        if let Some(call) = plan.corner_preference {
            let _ = self.set_u32_attribute(call);
        }
        if let Some(call) = plan.caption_color {
            let _ = self.set_u32_attribute(call);
        }
        let mut outcome = plan.outcome;
        if let Some(call) = plan.system_backdrop
            && !self.set_u32_attribute(call)
            && outcome == BackdropOutcome::Applied
        {
            outcome = BackdropOutcome::SolidFallback;
            let _ = self.set_u32_attribute(DwmAttributeCall {
                attribute: DWMWA_CAPTION_COLOR,
                value: fallback.0,
            });
        }
        let _ = self.extend_frame(plan.frame_margins);
        outcome
    }
}
