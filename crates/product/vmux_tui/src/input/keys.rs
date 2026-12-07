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

#[derive(Clone, Copy)]
pub(crate) struct CsiInput<'a>(pub(crate) &'a [u8]);

impl CsiInput<'_> {
    pub(crate) fn parse_csi_u(self) -> Option<(u32, u32, usize)> {
        let bytes = self.0;
        if bytes.len() < 4 || bytes[0] != 0x1b || bytes[1] != b'[' {
            return None;
        }
        let end = bytes[2..].iter().position(|&b| b == b'u')? + 2;
        let param_bytes = &bytes[2..end];
        if param_bytes.is_empty()
            || !param_bytes
                .iter()
                .all(|b| b.is_ascii_digit() || *b == b';' || *b == b':')
        {
            return None;
        }
        let body = std::str::from_utf8(param_bytes).ok()?;
        let mut parts = body.split(';');
        let code_part = parts.next()?.split(':').next()?;
        let codepoint = code_part.parse::<u32>().ok()?;
        let mods = match parts.next() {
            Some(value) => value
                .split(':')
                .next()?
                .parse::<u32>()
                .ok()?
                .checked_sub(1)?,
            None => 0,
        };
        Some((codepoint, mods, end + 1))
    }

    pub(crate) fn csi_len(self) -> Option<usize> {
        let [0x1b, b'[', rest @ ..] = self.0 else {
            return None;
        };
        let params = rest
            .iter()
            .take_while(|&&byte| (0x20..=0x3f).contains(&byte))
            .count();
        let has_final = rest
            .get(params)
            .is_some_and(|byte| (0x40..=0x7e).contains(byte));
        Some(params + 2 + usize::from(has_final))
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn modal_byte(self) -> Option<(u8, usize)> {
        let (codepoint, mods, consumed) = self.parse_csi_u()?;
        let shift = (mods & 1) != 0;
        let alt = (mods & 2) != 0;
        let ctrl = (mods & 4) != 0;
        let super_key = (mods & 8) != 0;
        if alt || super_key {
            return None;
        }
        let byte = u8::try_from(codepoint).ok()?;
        if ctrl {
            let lower = byte.to_ascii_lowercase();
            let mapped = if lower.is_ascii_lowercase() {
                lower - b'a' + 1
            } else if byte == b'[' {
                0x1b
            } else {
                return None;
            };
            return Some((mapped, consumed));
        }
        let mapped = match byte {
            0x1b => 0x1b,
            0x0d | 0x0a => b'\r',
            0x09 => b'\t',
            0x7f | 0x08 => 0x7f,
            0x20..=0x7e if shift && byte.is_ascii_lowercase() => byte.to_ascii_uppercase(),
            0x20..=0x7e => byte,
            _ => return None,
        };
        Some((mapped, consumed))
    }
}

impl TuiKeyEvent {
    pub(crate) fn parse_raw(bytes: &[u8]) -> Option<(Self, usize)> {
        let mut offset = 0usize;
        while offset < bytes.len() {
            let slice = &bytes[offset..];
            if let Some((event, consumed)) = Self::parse_csi_u(slice) {
                return Some((event, offset + consumed));
            }
            match slice {
                [0x1b, b'[' | b'O', b'A', ..] => {
                    return Some((Self::key(TuiKeyCode::Up), offset + 3));
                }
                [0x1b, b'[' | b'O', b'B', ..] => {
                    return Some((Self::key(TuiKeyCode::Down), offset + 3));
                }
                [0x1b, b'[' | b'O', b'C', ..] => {
                    return Some((Self::key(TuiKeyCode::Right), offset + 3));
                }
                [0x1b, b'[' | b'O', b'D', ..] => {
                    return Some((Self::key(TuiKeyCode::Left), offset + 3));
                }
                [0x1b, b'[' | b'O', b'H', ..] => {
                    return Some((Self::key(TuiKeyCode::Home), offset + 3));
                }
                [0x1b, b'[' | b'O', b'F', ..] => {
                    return Some((Self::key(TuiKeyCode::End), offset + 3));
                }
                [0x1b, b'[', b'3', b'~', ..] => {
                    return Some((Self::key(TuiKeyCode::Delete), offset + 4));
                }
                [0x1b, b'[', b'5', b'~', ..] => {
                    return Some((Self::key(TuiKeyCode::PageUp), offset + 4));
                }
                [0x1b, b'[', b'6', b'~', ..] => {
                    return Some((Self::key(TuiKeyCode::PageDown), offset + 4));
                }
                [0x1b, b'[', ..] => {
                    offset += CsiInput(slice).csi_len().unwrap_or(2);
                    continue;
                }
                [0x1b, b'O', _, ..] => {
                    offset += 3;
                    continue;
                }
                [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                    let mut event = Self::from_ascii(*byte)?;
                    event.alt = true;
                    return Some((event, offset + 2));
                }
                [0x1b, ..] => return Some((Self::key(TuiKeyCode::Esc), offset + 1)),
                [0x7f, ..] | [0x08, ..] => {
                    return Some((Self::key(TuiKeyCode::Backspace), offset + 1));
                }
                [b'\r', ..] | [b'\n', ..] => {
                    return Some((Self::key(TuiKeyCode::Enter), offset + 1));
                }
                [b'\t', ..] => return Some((Self::key(TuiKeyCode::Tab), offset + 1)),
                [byte, ..] if *byte < 0x80 => {
                    return Some((Self::from_ascii(*byte)?, offset + 1));
                }
                _ => {
                    let text = std::str::from_utf8(slice).ok()?;
                    let ch = text.chars().next()?;
                    return Some((Self::char(ch), offset + ch.len_utf8()));
                }
            }
        }
        None
    }

    fn parse_csi_u(bytes: &[u8]) -> Option<(Self, usize)> {
        let (codepoint, mods, consumed) = CsiInput(bytes).parse_csi_u()?;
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
        Some((event, consumed))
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

    #[test]
    fn rejects_non_csi_u_and_consumes_unrecognized_csi_sequences_cleanly() {
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x1b[1;5Cu"),
            Some((TuiKeyEvent::char('u'), 7))
        );
        assert_eq!(TuiKeyEvent::parse_raw(b"\x1b[1;5C"), None);
        assert_eq!(TuiKeyEvent::parse_raw(b"\x1b[200~"), None);
        assert_eq!(TuiKeyEvent::parse_raw(b"\x1b[99;0u"), None);
        assert_eq!(TuiKeyEvent::parse_raw(b"\x1b[99;u"), None);
        assert_eq!(
            TuiKeyEvent::parse_raw(b"\x1b[200~x"),
            Some((TuiKeyEvent::char('x'), 7))
        );
        assert_eq!(CsiInput(b"\x1b[1;5Cu").parse_csi_u(), None);
        assert_eq!(CsiInput(b"\x1b[1;5C").csi_len(), Some(6));
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn decoded_key_and_modal_byte_reject_malformed_csi_u_and_decode_kitty_keys() {
        assert_eq!(DecodedKey::parse(b"\x1b[1;5Cu"), None);
        assert_eq!(DecodedKey::parse(b"\x1b[1;5C"), None);
        assert_eq!(DecodedKey::parse(b"\x1b[99;0u"), None);
        assert_eq!(DecodedKey::parse(b"\x1b[99;u"), None);
        assert_eq!(CsiInput(b"\x1b[27u").modal_byte(), Some((0x1b, 5)));
        assert_eq!(CsiInput(b"\x1b[110;5u").modal_byte(), Some((0x0e, 8)));
        assert_eq!(CsiInput(b"\x1b[112;5u").modal_byte(), Some((0x10, 8)));
        assert_eq!(CsiInput(b"\x1b[117;5u").modal_byte(), Some((0x15, 8)));
        assert_eq!(CsiInput(b"\x1b[1;5Cu").modal_byte(), None);
    }
}
