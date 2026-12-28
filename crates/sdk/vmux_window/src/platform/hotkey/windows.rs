use std::ffi::c_void;
use std::ptr::null_mut;

use super::win32_codec::{Win32HotkeyId, Win32HotkeySpec};
use crate::hotkey::model::HotkeyChord;

pub(crate) const PRIMARY_MODIFIER_IS_SUPER: bool = false;

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterHotKey(hwnd: *mut c_void, id: i32, fs_modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(hwnd: *mut c_void, id: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

#[derive(Debug)]
pub(crate) struct NativeHotkeyHandle {
    id: i32,
}

impl TryFrom<(HotkeyChord, u32)> for NativeHotkeyHandle {
    type Error = String;

    fn try_from((chord, id): (HotkeyChord, u32)) -> Result<Self, Self::Error> {
        let win_id = Win32HotkeyId::try_from(id)?;
        let spec = Win32HotkeySpec::from(chord);
        let ok = unsafe { RegisterHotKey(null_mut(), win_id.0, spec.modifiers, spec.vk) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("RegisterHotKey failed with Win32 error {err}"));
        }
        Ok(Self { id: win_id.0 })
    }
}

impl Drop for NativeHotkeyHandle {
    fn drop(&mut self) {
        if self.id != 0 {
            unsafe {
                let _ = UnregisterHotKey(null_mut(), self.id);
            }
            self.id = 0;
        }
    }
}
