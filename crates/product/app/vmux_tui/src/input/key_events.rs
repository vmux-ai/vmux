use bevy::ecs::entity::Entity;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};

use super::DecodedKey;

impl DecodedKey {
    pub fn pty_bytes(self, raw: &[u8]) -> Vec<u8> {
        let Some(byte) = self.csi_byte else {
            return raw.to_vec();
        };
        if self.super_key {
            return Vec::new();
        }
        if byte == b'\r' && self.shift && !self.ctrl && !self.alt {
            return raw.to_vec();
        }
        let mut out = Vec::with_capacity(2);
        if self.alt {
            out.push(0x1b);
        }
        if byte == 0x7f || byte == 0x08 {
            out.push(if self.ctrl { 0x08 } else { 0x7f });
            return out;
        }
        if self.ctrl {
            let lower = byte.to_ascii_lowercase();
            if lower.is_ascii_lowercase() {
                out.push(lower - b'a' + 1);
            } else if byte == b'[' {
                out.push(0x1b);
            } else {
                out.push(byte);
            }
        } else if self.shift && byte.is_ascii_lowercase() {
            out.push(byte.to_ascii_uppercase());
        } else {
            out.push(byte);
        }
        out
    }

    pub fn keyboard_events(self, state: ButtonState, window: Entity) -> Vec<KeyboardInput> {
        let mut codes = Vec::with_capacity(5);
        if self.ctrl {
            codes.push(KeyCode::ControlLeft);
        }
        if self.shift {
            codes.push(KeyCode::ShiftLeft);
        }
        if self.alt {
            codes.push(KeyCode::AltLeft);
        }
        if self.super_key {
            codes.push(KeyCode::SuperLeft);
        }
        codes.push(self.key);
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
        let bs = DecodedKey::parse(b"\x1b[127u").unwrap();
        assert_eq!(bs.pty_bytes(b"\x1b[127u"), b"\x7f");

        let alt_bs = DecodedKey::parse(b"\x1b[127;3u").unwrap();
        assert_eq!(alt_bs.pty_bytes(b"\x1b[127;3u"), b"\x1b\x7f");

        let slash = DecodedKey::parse(b"\x1b[47u").unwrap();
        assert_eq!(slash.pty_bytes(b"\x1b[47u"), b"/");

        let shift_enter = DecodedKey::parse(b"\x1b[13;2u").unwrap();
        assert_eq!(shift_enter.pty_bytes(b"\x1b[13;2u"), b"\x1b[13;2u");
    }
}
