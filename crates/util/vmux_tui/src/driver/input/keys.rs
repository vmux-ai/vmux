#[cfg(feature = "runtime")]
use bevy::ecs::entity::Entity;
#[cfg(feature = "runtime")]
use bevy::input::ButtonState;
#[cfg(feature = "runtime")]
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};

use crate::framework::{TuiKeyCode, TuiKeyEvent};

#[cfg(feature = "runtime")]
const LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

#[cfg(feature = "runtime")]
const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: u16,
    pub col: u16,
    pub row: u16,
    pub pressed: bool,
    pub consumed: usize,
}

impl MouseEvent {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 6 || &bytes[..3] != b"\x1b[<" {
            return None;
        }
        let mut idx = 3usize;
        while idx < bytes.len() {
            let b = bytes[idx];
            if b == b'M' || b == b'm' {
                let body = std::str::from_utf8(&bytes[3..idx]).ok()?;
                let mut parts = body.split(';');
                let button = parts.next()?.parse::<u16>().ok()?;
                let col = parts.next()?.parse::<u16>().ok()?;
                let row = parts.next()?.parse::<u16>().ok()?;
                return Some(Self {
                    button,
                    col,
                    row,
                    pressed: b == b'M',
                    consumed: idx + 1,
                });
            }
            if !b.is_ascii_digit() && b != b';' {
                return None;
            }
            idx += 1;
        }
        None
    }
}

pub(crate) struct RawKeyParser;

impl RawKeyParser {
    pub(crate) fn parse(bytes: &[u8]) -> Option<(TuiKeyEvent, usize)> {
        if let Some(parsed) = Self::parse_csi_u(bytes) {
            return Some(parsed);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Up), 3)),
            [0x1b, b'[' | b'O', b'B', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Down), 3)),
            [0x1b, b'[' | b'O', b'C', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Right), 3)),
            [0x1b, b'[' | b'O', b'D', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Left), 3)),
            [0x1b, b'[' | b'O', b'H', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Home), 3)),
            [0x1b, b'[' | b'O', b'F', ..] => Some((TuiKeyEvent::key(TuiKeyCode::End), 3)),
            [0x1b, b'[', b'3', b'~', ..] => Some((TuiKeyEvent::key(TuiKeyCode::Delete), 4)),
            [0x1b, b'[', b'5', b'~', ..] => Some((TuiKeyEvent::key(TuiKeyCode::PageUp), 4)),
            [0x1b, b'[', b'6', b'~', ..] => Some((TuiKeyEvent::key(TuiKeyCode::PageDown), 4)),
            [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                let mut event = Self::from_ascii(*byte)?;
                event.alt = true;
                Some((event, 2))
            }
            [0x1b] => Some((TuiKeyEvent::key(TuiKeyCode::Esc), 1)),
            [0x7f] | [0x08] => Some((TuiKeyEvent::key(TuiKeyCode::Backspace), 1)),
            [b'\r'] | [b'\n'] => Some((TuiKeyEvent::key(TuiKeyCode::Enter), 1)),
            [b'\t'] => Some((TuiKeyEvent::key(TuiKeyCode::Tab), 1)),
            [byte, ..] if *byte < 0x80 => Some((Self::from_ascii(*byte)?, 1)),
            _ => {
                let text = std::str::from_utf8(bytes).ok()?;
                let ch = text.chars().next()?;
                Some((TuiKeyEvent::char(ch), ch.len_utf8()))
            }
        }
    }

    fn parse_csi_u(bytes: &[u8]) -> Option<(TuiKeyEvent, usize)> {
        if bytes.len() < 4 || bytes[0] != 0x1b || bytes[1] != b'[' {
            return None;
        }
        let end = bytes[2..].iter().position(|&b| b == b'u')? + 2;
        let body = std::str::from_utf8(&bytes[2..end]).ok()?;
        let mut parts = body.split(';');
        let code_part = parts.next()?.split(':').next()?;
        let codepoint = code_part.parse::<u32>().ok()?;
        let mods = parts
            .next()
            .and_then(|value| value.split(':').next())
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1)
            .saturating_sub(1);
        let mut event = match codepoint {
            0x1b => TuiKeyEvent::key(TuiKeyCode::Esc),
            0x0d | 0x0a => TuiKeyEvent::key(TuiKeyCode::Enter),
            0x09 => TuiKeyEvent::key(TuiKeyCode::Tab),
            0x7f | 0x08 => TuiKeyEvent::key(TuiKeyCode::Backspace),
            cp => {
                let ch = char::from_u32(cp)?;
                if ch.is_ascii() {
                    Self::from_ascii(ch as u8)?
                } else {
                    TuiKeyEvent::char(ch)
                }
            }
        };
        event.shift |= (mods & 1) != 0;
        event.alt |= (mods & 2) != 0;
        event.ctrl |= (mods & 4) != 0;
        Some((event, end + 1))
    }

    fn from_ascii(byte: u8) -> Option<TuiKeyEvent> {
        match byte {
            0x01..=0x1a => Some(TuiKeyEvent {
                code: TuiKeyCode::Char,
                ch: Some((b'a' + byte - 1) as char),
                ctrl: true,
                alt: false,
                shift: false,
            }),
            0x20..=0x7e => {
                let ch = byte as char;
                Some(TuiKeyEvent {
                    code: TuiKeyCode::Char,
                    ch: Some(ch),
                    ctrl: false,
                    alt: false,
                    shift: ch.is_ascii_uppercase(),
                })
            }
            _ => None,
        }
    }
}

#[cfg(feature = "runtime")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodedKey {
    pub key: KeyCode,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
    pub consumed: usize,
    csi_byte: Option<u8>,
}

#[cfg(feature = "runtime")]
impl DecodedKey {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if let Some(csi_u) = Self::parse_csi_u(bytes) {
            return Some(csi_u);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => Some(Self::plain(KeyCode::ArrowUp, 3)),
            [0x1b, b'[' | b'O', b'B', ..] => Some(Self::plain(KeyCode::ArrowDown, 3)),
            [0x1b, b'[' | b'O', b'C', ..] => Some(Self::plain(KeyCode::ArrowRight, 3)),
            [0x1b, b'[' | b'O', b'D', ..] => Some(Self::plain(KeyCode::ArrowLeft, 3)),
            [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                let mut inner = Self::parse_ascii(*byte)?;
                inner.alt = true;
                inner.consumed = 2;
                Some(inner)
            }
            [0x1b] => Some(Self::plain(KeyCode::Escape, 1)),
            [byte, ..] => Self::parse_ascii(*byte),
            [] => None,
        }
    }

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

    fn parse_csi_u(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 || bytes[0] != 0x1b || bytes[1] != b'[' {
            return None;
        }
        let end = bytes[2..].iter().position(|&b| b == b'u')? + 2;
        let body = std::str::from_utf8(&bytes[2..end]).ok()?;
        let mut parts = body.split(';');
        let code_part = parts.next()?.split(':').next()?;
        let codepoint = code_part.parse::<u32>().ok()?;
        let mods = parts
            .next()
            .and_then(|value| value.split(':').next())
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(1)
            .saturating_sub(1);
        let byte = u8::try_from(codepoint).ok()?;
        let mut decoded = if byte == 0x1b {
            Self::plain(KeyCode::Escape, end + 1)
        } else {
            Self::parse_ascii(byte)?
        };
        decoded.shift |= (mods & 1) != 0;
        decoded.alt |= (mods & 2) != 0;
        decoded.ctrl |= (mods & 4) != 0;
        decoded.super_key |= (mods & 8) != 0;
        decoded.consumed = end + 1;
        decoded.csi_byte = Some(byte);
        Some(decoded)
    }

    fn plain(key: KeyCode, consumed: usize) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
            alt: false,
            super_key: false,
            consumed,
            csi_byte: None,
        }
    }

    fn shifted(key: KeyCode) -> Self {
        Self {
            shift: true,
            ..Self::plain(key, 1)
        }
    }

    fn parse_ascii(byte: u8) -> Option<Self> {
        match byte {
            0x01..=0x1a if !matches!(byte, b'\t' | b'\r' | b'\n') => Some(Self {
                ctrl: true,
                ..Self::plain(LETTERS[(byte - 1) as usize], 1)
            }),
            b'a'..=b'z' => Some(Self::plain(LETTERS[(byte - b'a') as usize], 1)),
            b'A'..=b'Z' => Some(Self::shifted(LETTERS[(byte - b'A') as usize])),
            b'0'..=b'9' => Some(Self::plain(DIGITS[(byte - b'0') as usize], 1)),
            b'%' => Some(Self::shifted(KeyCode::Digit5)),
            b'"' => Some(Self::shifted(KeyCode::Quote)),
            b'&' => Some(Self::shifted(KeyCode::Digit7)),
            b'{' => Some(Self::shifted(KeyCode::BracketLeft)),
            b'}' => Some(Self::shifted(KeyCode::BracketRight)),
            b'<' => Some(Self::shifted(KeyCode::Comma)),
            b'>' => Some(Self::shifted(KeyCode::Period)),
            b'=' => Some(Self::plain(KeyCode::Equal, 1)),
            b'-' => Some(Self::plain(KeyCode::Minus, 1)),
            b'[' => Some(Self::plain(KeyCode::BracketLeft, 1)),
            b']' => Some(Self::plain(KeyCode::BracketRight, 1)),
            b'\'' => Some(Self::plain(KeyCode::Quote, 1)),
            b',' => Some(Self::plain(KeyCode::Comma, 1)),
            b'.' => Some(Self::plain(KeyCode::Period, 1)),
            b' ' => Some(Self::plain(KeyCode::Space, 1)),
            b'\r' | b'\n' => Some(Self::plain(KeyCode::Enter, 1)),
            b'\t' => Some(Self::plain(KeyCode::Tab, 1)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_key_parser_decodes_arrows_ctrl_and_csi_u() {
        assert_eq!(
            RawKeyParser::parse(b"\x1b[A"),
            Some((TuiKeyEvent::key(TuiKeyCode::Up), 3))
        );
        let (ctrl_c, consumed) = RawKeyParser::parse(b"\x03").unwrap();
        assert_eq!(consumed, 1);
        assert!(ctrl_c.is_ctrl('c'));
        let (csi_c, csi_len) = RawKeyParser::parse(b"\x1b[99;5u").unwrap();
        assert_eq!(csi_len, 7);
        assert!(csi_c.is_ctrl('c'));
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn decodes_ctrl_chords_shifted_split_symbols_arrows_and_sgr_mouse() {
        let leader = DecodedKey::parse(b"\x02").unwrap();
        assert_eq!(
            (leader.key, leader.ctrl, leader.shift),
            (KeyCode::KeyB, true, false)
        );
        let vsplit = DecodedKey::parse(b"%").unwrap();
        assert_eq!((vsplit.key, vsplit.shift), (KeyCode::Digit5, true));
        let hsplit = DecodedKey::parse(b"\"").unwrap();
        assert_eq!((hsplit.key, hsplit.shift), (KeyCode::Quote, true));
        let left = DecodedKey::parse(b"\x1b[D").unwrap();
        assert_eq!((left.key, left.consumed), (KeyCode::ArrowLeft, 3));
        let click = MouseEvent::parse(b"\x1b[<0;12;5M").unwrap();
        assert_eq!(
            (click.button, click.col, click.row, click.pressed),
            (0, 12, 5, true)
        );
        let super_shift_z = DecodedKey::parse(b"\x1b[122;10u").unwrap();
        assert_eq!(
            (
                super_shift_z.key,
                super_shift_z.super_key,
                super_shift_z.shift
            ),
            (KeyCode::KeyZ, true, true)
        );
        let ctrl_c = DecodedKey::parse(b"\x1b[99;5u").unwrap();
        assert_eq!(ctrl_c.pty_bytes(b"\x1b[99;5u"), vec![0x03]);
    }
}
