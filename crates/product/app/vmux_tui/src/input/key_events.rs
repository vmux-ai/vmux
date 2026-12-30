#[cfg(test)]
use bevy_ecs::entity::Entity;
#[cfg(test)]
use bevy_input::ButtonState;
use bevy_input::keyboard::KeyCode;
#[cfg(test)]
use bevy_input::keyboard::{Key, KeyboardInput, NativeKey};

use super::DecodedKey;

impl From<DecodedKey> for Option<Vec<u8>> {
    fn from(decoded: DecodedKey) -> Self {
        let byte = decoded.csi_byte?;
        if decoded.super_key {
            return Some(Vec::new());
        }
        if byte == b'\r' && decoded.shift && !decoded.ctrl && !decoded.alt {
            return None;
        }
        let mut out = Vec::with_capacity(2);
        if decoded.alt {
            out.push(0x1b);
        }
        if byte == 0x7f || byte == 0x08 {
            out.push(if decoded.ctrl { 0x08 } else { 0x7f });
            return Some(out);
        }
        if decoded.ctrl {
            let lower = byte.to_ascii_lowercase();
            if lower.is_ascii_lowercase() {
                out.push(lower - b'a' + 1);
            } else if byte == b'[' {
                out.push(0x1b);
            } else {
                out.push(byte);
            }
        } else if decoded.shift && byte.is_ascii_lowercase() {
            out.push(byte.to_ascii_uppercase());
        } else {
            out.push(byte);
        }
        Some(out)
    }
}

impl From<DecodedKey> for Vec<KeyCode> {
    fn from(decoded: DecodedKey) -> Self {
        let mut codes = Self::with_capacity(5);
        if decoded.ctrl {
            codes.push(KeyCode::ControlLeft);
        }
        if decoded.shift {
            codes.push(KeyCode::ShiftLeft);
        }
        if decoded.alt {
            codes.push(KeyCode::AltLeft);
        }
        if decoded.super_key {
            codes.push(KeyCode::SuperLeft);
        }
        codes.push(decoded.key);
        codes
    }
}

#[cfg(test)]
impl DecodedKey {
    pub fn pty_bytes(self, raw: &[u8]) -> Vec<u8> {
        Option::<Vec<u8>>::from(self).unwrap_or_else(|| raw.to_vec())
    }

    pub fn keyboard_events(self, state: ButtonState, window: Entity) -> Vec<KeyboardInput> {
        let mut codes = Vec::<KeyCode>::from(self);
        if state == ButtonState::Released {
            codes.reverse();
        }
        codes
            .into_iter()
            .map(|key_code| KeyboardInput {
                key_code,
                logical_key: Key::Unidentified(NativeKey::Unidentified),
                state,
                text: None,
                repeat: false,
                window,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csi_u_translates_backspace_punctuation_and_preserves_shift_enter() {
        let bs = DecodedKey::try_from(b"\x1b[127u".as_slice()).unwrap();
        assert_eq!(bs.pty_bytes(b"\x1b[127u"), b"\x7f");

        let alt_bs = DecodedKey::try_from(b"\x1b[127;3u".as_slice()).unwrap();
        assert_eq!(alt_bs.pty_bytes(b"\x1b[127;3u"), b"\x1b\x7f");

        let slash = DecodedKey::try_from(b"\x1b[47u".as_slice()).unwrap();
        assert_eq!(slash.pty_bytes(b"\x1b[47u"), b"/");

        let shift_enter = DecodedKey::try_from(b"\x1b[13;2u".as_slice()).unwrap();
        assert_eq!(shift_enter.pty_bytes(b"\x1b[13;2u"), b"\x1b[13;2u");
    }
}
