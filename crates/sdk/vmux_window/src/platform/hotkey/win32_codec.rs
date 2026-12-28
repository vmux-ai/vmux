use serde::{Deserialize, Serialize};

use crate::hotkey::model::{HotkeyChord, HotkeyKey, HotkeyModifiers};

pub(crate) const MOD_ALT: u32 = 0x0001;
pub(crate) const MOD_CONTROL: u32 = 0x0002;
pub(crate) const MOD_SHIFT: u32 = 0x0004;
pub(crate) const MOD_WIN: u32 = 0x0008;
pub(crate) const MOD_NOREPEAT: u32 = 0x4000;
pub(crate) const WIN32_MAX_HOTKEY_ID: u32 = 0xBFFF;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Win32Modifiers(pub(crate) u32);

impl From<HotkeyModifiers> for Win32Modifiers {
    fn from(modifiers: HotkeyModifiers) -> Self {
        let mut mask = MOD_NOREPEAT;
        if modifiers.alt {
            mask |= MOD_ALT;
        }
        if modifiers.control {
            mask |= MOD_CONTROL;
        }
        if modifiers.shift {
            mask |= MOD_SHIFT;
        }
        if modifiers.super_key {
            mask |= MOD_WIN;
        }
        Self(mask)
    }
}

impl From<Win32Modifiers> for HotkeyModifiers {
    fn from(mask: Win32Modifiers) -> Self {
        Self {
            shift: (mask.0 & MOD_SHIFT) != 0,
            control: (mask.0 & MOD_CONTROL) != 0,
            alt: (mask.0 & MOD_ALT) != 0,
            super_key: (mask.0 & MOD_WIN) != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Win32VirtualKey(pub(crate) u32);

impl From<HotkeyKey> for Win32VirtualKey {
    fn from(key: HotkeyKey) -> Self {
        let vk = match key {
            HotkeyKey::A => 0x41,
            HotkeyKey::B => 0x42,
            HotkeyKey::C => 0x43,
            HotkeyKey::D => 0x44,
            HotkeyKey::E => 0x45,
            HotkeyKey::F => 0x46,
            HotkeyKey::G => 0x47,
            HotkeyKey::H => 0x48,
            HotkeyKey::I => 0x49,
            HotkeyKey::J => 0x4A,
            HotkeyKey::K => 0x4B,
            HotkeyKey::L => 0x4C,
            HotkeyKey::M => 0x4D,
            HotkeyKey::N => 0x4E,
            HotkeyKey::O => 0x4F,
            HotkeyKey::P => 0x50,
            HotkeyKey::Q => 0x51,
            HotkeyKey::R => 0x52,
            HotkeyKey::S => 0x53,
            HotkeyKey::T => 0x54,
            HotkeyKey::U => 0x55,
            HotkeyKey::V => 0x56,
            HotkeyKey::W => 0x57,
            HotkeyKey::X => 0x58,
            HotkeyKey::Y => 0x59,
            HotkeyKey::Z => 0x5A,
            HotkeyKey::Digit0 => 0x30,
            HotkeyKey::Digit1 => 0x31,
            HotkeyKey::Digit2 => 0x32,
            HotkeyKey::Digit3 => 0x33,
            HotkeyKey::Digit4 => 0x34,
            HotkeyKey::Digit5 => 0x35,
            HotkeyKey::Digit6 => 0x36,
            HotkeyKey::Digit7 => 0x37,
            HotkeyKey::Digit8 => 0x38,
            HotkeyKey::Digit9 => 0x39,
            HotkeyKey::F1 => 0x70,
            HotkeyKey::F2 => 0x71,
            HotkeyKey::F3 => 0x72,
            HotkeyKey::F4 => 0x73,
            HotkeyKey::F5 => 0x74,
            HotkeyKey::F6 => 0x75,
            HotkeyKey::F7 => 0x76,
            HotkeyKey::F8 => 0x77,
            HotkeyKey::F9 => 0x78,
            HotkeyKey::F10 => 0x79,
            HotkeyKey::F11 => 0x7A,
            HotkeyKey::F12 => 0x7B,
            HotkeyKey::Space => 0x20,
            HotkeyKey::Enter => 0x0D,
            HotkeyKey::Escape => 0x1B,
            HotkeyKey::Tab => 0x09,
            HotkeyKey::Backspace => 0x08,
            HotkeyKey::Delete => 0x2E,
            HotkeyKey::Left => 0x25,
            HotkeyKey::Up => 0x26,
            HotkeyKey::Right => 0x27,
            HotkeyKey::Down => 0x28,
            HotkeyKey::Comma => 0xBC,
            HotkeyKey::Period => 0xBE,
            HotkeyKey::Slash => 0xBF,
            HotkeyKey::Semicolon => 0xBA,
            HotkeyKey::Minus => 0xBD,
            HotkeyKey::Equal => 0xBB,
            HotkeyKey::BracketLeft => 0xDB,
            HotkeyKey::BracketRight => 0xDD,
            HotkeyKey::Backslash => 0xDC,
            HotkeyKey::Grave => 0xC0,
        };
        Self(vk)
    }
}

impl TryFrom<Win32VirtualKey> for HotkeyKey {
    type Error = String;

    fn try_from(value: Win32VirtualKey) -> Result<Self, Self::Error> {
        let key = match value.0 {
            0x41 => Self::A,
            0x42 => Self::B,
            0x43 => Self::C,
            0x44 => Self::D,
            0x45 => Self::E,
            0x46 => Self::F,
            0x47 => Self::G,
            0x48 => Self::H,
            0x49 => Self::I,
            0x4A => Self::J,
            0x4B => Self::K,
            0x4C => Self::L,
            0x4D => Self::M,
            0x4E => Self::N,
            0x4F => Self::O,
            0x50 => Self::P,
            0x51 => Self::Q,
            0x52 => Self::R,
            0x53 => Self::S,
            0x54 => Self::T,
            0x55 => Self::U,
            0x56 => Self::V,
            0x57 => Self::W,
            0x58 => Self::X,
            0x59 => Self::Y,
            0x5A => Self::Z,
            0x30 => Self::Digit0,
            0x31 => Self::Digit1,
            0x32 => Self::Digit2,
            0x33 => Self::Digit3,
            0x34 => Self::Digit4,
            0x35 => Self::Digit5,
            0x36 => Self::Digit6,
            0x37 => Self::Digit7,
            0x38 => Self::Digit8,
            0x39 => Self::Digit9,
            0x70 => Self::F1,
            0x71 => Self::F2,
            0x72 => Self::F3,
            0x73 => Self::F4,
            0x74 => Self::F5,
            0x75 => Self::F6,
            0x76 => Self::F7,
            0x77 => Self::F8,
            0x78 => Self::F9,
            0x79 => Self::F10,
            0x7A => Self::F11,
            0x7B => Self::F12,
            0x20 => Self::Space,
            0x0D => Self::Enter,
            0x1B => Self::Escape,
            0x09 => Self::Tab,
            0x08 => Self::Backspace,
            0x2E => Self::Delete,
            0x25 => Self::Left,
            0x26 => Self::Up,
            0x27 => Self::Right,
            0x28 => Self::Down,
            0xBC => Self::Comma,
            0xBE => Self::Period,
            0xBF => Self::Slash,
            0xBA => Self::Semicolon,
            0xBD => Self::Minus,
            0xBB => Self::Equal,
            0xDB => Self::BracketLeft,
            0xDD => Self::BracketRight,
            0xDC => Self::Backslash,
            0xC0 => Self::Grave,
            other => return Err(format!("unknown Win32 virtual key 0x{other:02X}")),
        };
        Ok(key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Win32HotkeySpec {
    pub(crate) modifiers: u32,
    pub(crate) vk: u32,
}

impl From<HotkeyChord> for Win32HotkeySpec {
    fn from(chord: HotkeyChord) -> Self {
        Self {
            modifiers: Win32Modifiers::from(chord.modifiers).0,
            vk: Win32VirtualKey::from(chord.key).0,
        }
    }
}

impl From<Win32HotkeySpec> for (u32, u32) {
    fn from(spec: Win32HotkeySpec) -> Self {
        (spec.modifiers, spec.vk)
    }
}

impl TryFrom<Win32HotkeySpec> for HotkeyChord {
    type Error = String;

    fn try_from(spec: Win32HotkeySpec) -> Result<Self, Self::Error> {
        Ok(Self {
            modifiers: HotkeyModifiers::from(Win32Modifiers(spec.modifiers)),
            key: HotkeyKey::try_from(Win32VirtualKey(spec.vk))?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Win32HotkeyId(pub(crate) i32);

impl TryFrom<u32> for Win32HotkeyId {
    type Error = String;

    fn try_from(id: u32) -> Result<Self, Self::Error> {
        if id == 0 || id > WIN32_MAX_HOTKEY_ID {
            return Err(format!(
                "Win32 hotkey id {id} is outside valid application range 1..={WIN32_MAX_HOTKEY_ID}"
            ));
        }
        Ok(Self(id as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_modifiers_and_virtual_keys_roundtrip() {
        let chord = HotkeyChord {
            modifiers: HotkeyModifiers {
                shift: true,
                control: true,
                alt: true,
                super_key: true,
            },
            key: HotkeyKey::K,
        };
        let spec = Win32HotkeySpec::from(chord);
        assert_eq!(
            spec.modifiers,
            MOD_NOREPEAT | MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_WIN
        );
        assert_eq!(spec.vk, 0x4B);
        assert_eq!(<(u32, u32)>::from(spec), (spec.modifiers, 0x4B));
        assert_eq!(HotkeyChord::try_from(spec).expect("roundtrip chord"), chord);

        let all_keys = [
            HotkeyKey::A,
            HotkeyKey::B,
            HotkeyKey::C,
            HotkeyKey::D,
            HotkeyKey::E,
            HotkeyKey::F,
            HotkeyKey::G,
            HotkeyKey::H,
            HotkeyKey::I,
            HotkeyKey::J,
            HotkeyKey::K,
            HotkeyKey::L,
            HotkeyKey::M,
            HotkeyKey::N,
            HotkeyKey::O,
            HotkeyKey::P,
            HotkeyKey::Q,
            HotkeyKey::R,
            HotkeyKey::S,
            HotkeyKey::T,
            HotkeyKey::U,
            HotkeyKey::V,
            HotkeyKey::W,
            HotkeyKey::X,
            HotkeyKey::Y,
            HotkeyKey::Z,
            HotkeyKey::Digit0,
            HotkeyKey::Digit1,
            HotkeyKey::Digit2,
            HotkeyKey::Digit3,
            HotkeyKey::Digit4,
            HotkeyKey::Digit5,
            HotkeyKey::Digit6,
            HotkeyKey::Digit7,
            HotkeyKey::Digit8,
            HotkeyKey::Digit9,
            HotkeyKey::F1,
            HotkeyKey::F2,
            HotkeyKey::F3,
            HotkeyKey::F4,
            HotkeyKey::F5,
            HotkeyKey::F6,
            HotkeyKey::F7,
            HotkeyKey::F8,
            HotkeyKey::F9,
            HotkeyKey::F10,
            HotkeyKey::F11,
            HotkeyKey::F12,
            HotkeyKey::Space,
            HotkeyKey::Enter,
            HotkeyKey::Escape,
            HotkeyKey::Tab,
            HotkeyKey::Backspace,
            HotkeyKey::Delete,
            HotkeyKey::Up,
            HotkeyKey::Down,
            HotkeyKey::Left,
            HotkeyKey::Right,
            HotkeyKey::Comma,
            HotkeyKey::Period,
            HotkeyKey::Slash,
            HotkeyKey::Semicolon,
            HotkeyKey::Minus,
            HotkeyKey::Equal,
            HotkeyKey::BracketLeft,
            HotkeyKey::BracketRight,
            HotkeyKey::Backslash,
            HotkeyKey::Grave,
        ];
        for key in all_keys {
            let vk = Win32VirtualKey::from(key);
            assert_eq!(HotkeyKey::try_from(vk).expect("vk roundtrip"), key);
        }
    }

    #[test]
    fn validates_win32_hotkey_id_bounds() {
        assert!(Win32HotkeyId::try_from(0).is_err());
        assert_eq!(Win32HotkeyId::try_from(1).expect("id 1").0, 1);
        assert_eq!(
            Win32HotkeyId::try_from(WIN32_MAX_HOTKEY_ID)
                .expect("max id")
                .0,
            WIN32_MAX_HOTKEY_ID as i32
        );
        assert!(Win32HotkeyId::try_from(WIN32_MAX_HOTKEY_ID + 1).is_err());
    }
}
