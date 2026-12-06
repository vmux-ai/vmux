use crate::framework::{TuiKeyCode, TuiKeyEvent};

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

impl TuiKeyEvent {
    pub(crate) fn parse_raw(bytes: &[u8]) -> Option<(Self, usize)> {
        if let Some(parsed) = Self::parse_csi_u(bytes) {
            return Some(parsed);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => Some((Self::key(TuiKeyCode::Up), 3)),
            [0x1b, b'[' | b'O', b'B', ..] => Some((Self::key(TuiKeyCode::Down), 3)),
            [0x1b, b'[' | b'O', b'C', ..] => Some((Self::key(TuiKeyCode::Right), 3)),
            [0x1b, b'[' | b'O', b'D', ..] => Some((Self::key(TuiKeyCode::Left), 3)),
            [0x1b, b'[' | b'O', b'H', ..] => Some((Self::key(TuiKeyCode::Home), 3)),
            [0x1b, b'[' | b'O', b'F', ..] => Some((Self::key(TuiKeyCode::End), 3)),
            [0x1b, b'[', b'3', b'~', ..] => Some((Self::key(TuiKeyCode::Delete), 4)),
            [0x1b, b'[', b'5', b'~', ..] => Some((Self::key(TuiKeyCode::PageUp), 4)),
            [0x1b, b'[', b'6', b'~', ..] => Some((Self::key(TuiKeyCode::PageDown), 4)),
            [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                let mut event = Self::from_ascii(*byte)?;
                event.alt = true;
                Some((event, 2))
            }
            [0x1b, ..] => Some((Self::key(TuiKeyCode::Esc), 1)),
            [0x7f, ..] | [0x08, ..] => Some((Self::key(TuiKeyCode::Backspace), 1)),
            [b'\r', ..] | [b'\n', ..] => Some((Self::key(TuiKeyCode::Enter), 1)),
            [b'\t', ..] => Some((Self::key(TuiKeyCode::Tab), 1)),
            [byte, ..] if *byte < 0x80 => Some((Self::from_ascii(*byte)?, 1)),
            _ => {
                let text = std::str::from_utf8(bytes).ok()?;
                let ch = text.chars().next()?;
                Some((Self::char(ch), ch.len_utf8()))
            }
        }
    }

    fn parse_csi_u(bytes: &[u8]) -> Option<(Self, usize)> {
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
            0x1b => Self::key(TuiKeyCode::Esc),
            0x0d | 0x0a => Self::key(TuiKeyCode::Enter),
            0x09 => Self::key(TuiKeyCode::Tab),
            0x7f | 0x08 => Self::key(TuiKeyCode::Backspace),
            cp => {
                let ch = char::from_u32(cp)?;
                if ch.is_ascii() {
                    Self::from_ascii(ch as u8)?
                } else {
                    Self::char(ch)
                }
            }
        };
        event.shift |= (mods & 1) != 0;
        event.alt |= (mods & 2) != 0;
        event.ctrl |= (mods & 4) != 0;
        Some((event, end + 1))
    }

    fn from_ascii(byte: u8) -> Option<Self> {
        match byte {
            0x01..=0x1a => Some(Self {
                code: TuiKeyCode::Char,
                ch: Some((b'a' + byte - 1) as char),
                ctrl: true,
                alt: false,
                shift: false,
            }),
            0x20..=0x7e => {
                let ch = byte as char;
                Some(Self {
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

#[cfg(test)]
mod tests {
    #[cfg(feature = "runtime")]
    use bevy::input::keyboard::KeyCode;

    use super::*;
    #[cfg(feature = "runtime")]
    use crate::input::DecodedKey;

    #[test]
    fn raw_key_parser_decodes_arrows_ctrl_and_csi_u() {
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x1b[A"),
            Some((TuiKeyEvent::key(TuiKeyCode::Up), 3))
        );
        let (ctrl_c, consumed) = TuiKeyEvent::parse_raw(b"\x03").unwrap();
        assert_eq!(consumed, 1);
        assert!(ctrl_c.is_ctrl('c'));
        let (csi_c, csi_len) = TuiKeyEvent::parse_raw(b"\x1b[99;5u").unwrap();
        assert_eq!(csi_len, 7);
        assert!(csi_c.is_ctrl('c'));

        assert_eq!(
            TuiKeyEvent::parse_raw(b"\r\r"),
            Some((TuiKeyEvent::key(TuiKeyCode::Enter), 1))
        );
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\n!"),
            Some((TuiKeyEvent::key(TuiKeyCode::Enter), 1))
        );
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\t!"),
            Some((TuiKeyEvent::key(TuiKeyCode::Tab), 1))
        );
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x7f!"),
            Some((TuiKeyEvent::key(TuiKeyCode::Backspace), 1))
        );
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x08!"),
            Some((TuiKeyEvent::key(TuiKeyCode::Backspace), 1))
        );
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x1b "),
            Some((TuiKeyEvent::key(TuiKeyCode::Esc), 1))
        );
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
