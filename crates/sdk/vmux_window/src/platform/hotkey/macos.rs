use std::ffi::c_void;
use std::ptr;

use crate::hotkey::model::{HotkeyChord, HotkeyKey, HotkeyModifiers};

pub(crate) const PRIMARY_MODIFIER_IS_SUPER: bool = true;

const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"VMUX");
const CMD_KEY_MASK: u32 = 1 << 8;
const SHIFT_KEY_MASK: u32 = 1 << 9;
const OPTION_KEY_MASK: u32 = 1 << 11;
const CONTROL_KEY_MASK: u32 = 1 << 12;

#[repr(C)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn RegisterEventHotKey(
        hot_key_code: u32,
        hot_key_modifiers: u32,
        hot_key_id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key_ref: *mut c_void) -> i32;
}

struct CarbonKeyCode(u32);

impl From<HotkeyKey> for CarbonKeyCode {
    fn from(key: HotkeyKey) -> Self {
        let code = match key {
            HotkeyKey::A => 0x00,
            HotkeyKey::S => 0x01,
            HotkeyKey::D => 0x02,
            HotkeyKey::F => 0x03,
            HotkeyKey::H => 0x04,
            HotkeyKey::G => 0x05,
            HotkeyKey::Z => 0x06,
            HotkeyKey::X => 0x07,
            HotkeyKey::C => 0x08,
            HotkeyKey::V => 0x09,
            HotkeyKey::B => 0x0B,
            HotkeyKey::Q => 0x0C,
            HotkeyKey::W => 0x0D,
            HotkeyKey::E => 0x0E,
            HotkeyKey::R => 0x0F,
            HotkeyKey::Y => 0x10,
            HotkeyKey::T => 0x11,
            HotkeyKey::Digit1 => 0x12,
            HotkeyKey::Digit2 => 0x13,
            HotkeyKey::Digit3 => 0x14,
            HotkeyKey::Digit4 => 0x15,
            HotkeyKey::Digit6 => 0x16,
            HotkeyKey::Digit5 => 0x17,
            HotkeyKey::Equal => 0x18,
            HotkeyKey::Digit9 => 0x19,
            HotkeyKey::Digit7 => 0x1A,
            HotkeyKey::Minus => 0x1B,
            HotkeyKey::Digit8 => 0x1C,
            HotkeyKey::Digit0 => 0x1D,
            HotkeyKey::BracketRight => 0x1E,
            HotkeyKey::O => 0x1F,
            HotkeyKey::U => 0x20,
            HotkeyKey::BracketLeft => 0x21,
            HotkeyKey::I => 0x22,
            HotkeyKey::P => 0x23,
            HotkeyKey::Enter => 0x24,
            HotkeyKey::L => 0x25,
            HotkeyKey::J => 0x26,
            HotkeyKey::K => 0x28,
            HotkeyKey::Semicolon => 0x29,
            HotkeyKey::Backslash => 0x2A,
            HotkeyKey::Comma => 0x2B,
            HotkeyKey::Slash => 0x2C,
            HotkeyKey::N => 0x2D,
            HotkeyKey::M => 0x2E,
            HotkeyKey::Period => 0x2F,
            HotkeyKey::Tab => 0x30,
            HotkeyKey::Space => 0x31,
            HotkeyKey::Grave => 0x32,
            HotkeyKey::Backspace => 0x33,
            HotkeyKey::Escape => 0x35,
            HotkeyKey::F5 => 0x60,
            HotkeyKey::F6 => 0x61,
            HotkeyKey::F7 => 0x62,
            HotkeyKey::F3 => 0x63,
            HotkeyKey::F8 => 0x64,
            HotkeyKey::F9 => 0x65,
            HotkeyKey::F11 => 0x67,
            HotkeyKey::F10 => 0x6D,
            HotkeyKey::F12 => 0x6F,
            HotkeyKey::Delete => 0x75,
            HotkeyKey::F4 => 0x76,
            HotkeyKey::F2 => 0x78,
            HotkeyKey::F1 => 0x7A,
            HotkeyKey::Left => 0x7B,
            HotkeyKey::Right => 0x7C,
            HotkeyKey::Down => 0x7D,
            HotkeyKey::Up => 0x7E,
        };
        Self(code)
    }
}

struct CarbonModifiers(u32);

impl From<HotkeyModifiers> for CarbonModifiers {
    fn from(modifiers: HotkeyModifiers) -> Self {
        let mut mask = 0_u32;
        if modifiers.super_key {
            mask |= CMD_KEY_MASK;
        }
        if modifiers.shift {
            mask |= SHIFT_KEY_MASK;
        }
        if modifiers.alt {
            mask |= OPTION_KEY_MASK;
        }
        if modifiers.control {
            mask |= CONTROL_KEY_MASK;
        }
        Self(mask)
    }
}

#[derive(Debug)]
pub(crate) struct NativeHotkeyHandle {
    raw: usize,
}

impl TryFrom<(HotkeyChord, u32)> for NativeHotkeyHandle {
    type Error = String;

    fn try_from((chord, id): (HotkeyChord, u32)) -> Result<Self, Self::Error> {
        let target = unsafe { GetApplicationEventTarget() };
        if target.is_null() {
            return Err("macOS application event target is unavailable".to_string());
        }
        let key_code = CarbonKeyCode::from(chord.key);
        let modifiers = CarbonModifiers::from(chord.modifiers);
        let hot_key_id = EventHotKeyId {
            signature: HOTKEY_SIGNATURE,
            id,
        };
        let mut out_ref: *mut c_void = ptr::null_mut();
        let status = unsafe {
            RegisterEventHotKey(key_code.0, modifiers.0, hot_key_id, target, 0, &mut out_ref)
        };
        if status != 0 || out_ref.is_null() {
            return Err(format!("RegisterEventHotKey failed with OSStatus {status}"));
        }
        Ok(Self {
            raw: out_ref as usize,
        })
    }
}

impl Drop for NativeHotkeyHandle {
    fn drop(&mut self) {
        if self.raw != 0 {
            unsafe {
                let _ = UnregisterEventHotKey(self.raw as *mut c_void);
            }
            self.raw = 0;
        }
    }
}
