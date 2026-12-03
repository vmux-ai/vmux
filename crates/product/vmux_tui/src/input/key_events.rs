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
        let mut out = Vec::with_capacity(2);
        if self.alt {
            out.push(0x1b);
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
