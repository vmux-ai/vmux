use std::str;

use crate::framework::{TuiKeyCode, TuiKeyEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: u16,
    pub col: u16,
    pub row: u16,
    pub pressed: bool,
    pub consumed: usize,
}

impl TryFrom<&[u8]> for MouseEvent {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, ()> {
        if bytes.len() < 6 || &bytes[..3] != b"\x1b[<" {
            return Err(());
        }
        let mut idx = 3usize;
        while idx < bytes.len() {
            let b = bytes[idx];
            if b == b'M' || b == b'm' {
                let body = str::from_utf8(&bytes[3..idx]).map_err(|_| ())?;
                let mut parts = body.split(';');
                let button = parts.next().ok_or(())?.parse::<u16>().map_err(|_| ())?;
                let col = parts.next().ok_or(())?.parse::<u16>().map_err(|_| ())?;
                let row = parts.next().ok_or(())?.parse::<u16>().map_err(|_| ())?;
                return Ok(Self {
                    button,
                    col,
                    row,
                    pressed: b == b'M',
                    consumed: idx + 1,
                });
            }
            if !b.is_ascii_digit() && b != b';' {
                return Err(());
            }
            idx += 1;
        }
        Err(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CsiInput<'a>(pub(crate) &'a [u8]);

impl From<CsiInput<'_>> for Option<(u32, u32, usize)> {
    fn from(input: CsiInput<'_>) -> Self {
        let bytes = input.0;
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
        let body = str::from_utf8(param_bytes).ok()?;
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
}

#[cfg(feature = "runtime")]
impl From<CsiInput<'_>> for Option<(u8, usize)> {
    fn from(input: CsiInput<'_>) -> Self {
        let (codepoint, mods, consumed) = Option::<(u32, u32, usize)>::from(input)?;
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

impl From<CsiInput<'_>> for Option<usize> {
    fn from(input: CsiInput<'_>) -> Self {
        let [0x1b, b'[', rest @ ..] = input.0 else {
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
}

impl From<CsiInput<'_>> for bool {
    fn from(input: CsiInput<'_>) -> Self {
        let bytes = input.0;
        if bytes.is_empty() || bytes[0] != 0x1b {
            return false;
        }
        if bytes.len() == 1 {
            return true;
        }
        if bytes[1] == b'O' {
            return bytes.len() == 2;
        }
        if bytes[1] == b'[' {
            if bytes.len() == 2 {
                return true;
            }
            if bytes[2] == b'<' {
                return !bytes[3..].iter().any(|&b| b == b'M' || b == b'm') && bytes.len() < 32;
            }
            return !bytes[2..].iter().any(|&b| (0x40..=0x7e).contains(&b)) && bytes.len() < 32;
        }
        false
    }
}

pub(crate) struct RawKeyInput<'a>(pub(crate) &'a [u8]);

impl From<RawKeyInput<'_>> for Option<(TuiKeyEvent, usize)> {
    fn from(input: RawKeyInput<'_>) -> Self {
        let from_ascii = |byte: u8| -> Option<TuiKeyEvent> {
            match byte {
                0x01..=0x1a => {
                    let mut event = TuiKeyEvent::from((b'a' + byte - 1) as char);
                    event.ctrl = true;
                    Some(event)
                }
                0x20..=0x7e => {
                    let ch = byte as char;
                    let mut event = TuiKeyEvent::from(ch);
                    event.shift = ch.is_ascii_uppercase();
                    Some(event)
                }
                _ => None,
            }
        };
        let bytes = input.0;
        let mut offset = 0usize;
        while offset < bytes.len() {
            let slice = &bytes[offset..];
            if let Some((codepoint, mods, consumed)) =
                Option::<(u32, u32, usize)>::from(CsiInput(slice))
            {
                if (mods & 8) != 0 {
                    return None;
                }
                let mut event = match codepoint {
                    0x1b => TuiKeyEvent::from(TuiKeyCode::Esc),
                    0x0d | 0x0a => TuiKeyEvent::from(TuiKeyCode::Enter),
                    0x09 => TuiKeyEvent::from(TuiKeyCode::Tab),
                    0x7f | 0x08 => TuiKeyEvent::from(TuiKeyCode::Backspace),
                    cp => {
                        let ch = char::from_u32(cp)?;
                        if ch.is_ascii() {
                            from_ascii(ch as u8)?
                        } else {
                            TuiKeyEvent::from(ch)
                        }
                    }
                };
                event.shift |= (mods & 1) != 0;
                event.alt |= (mods & 2) != 0;
                event.ctrl |= (mods & 4) != 0;
                return Some((event, offset + consumed));
            }
            let (event, consumed) = match slice {
                [0x1b, b'[' | b'O', b'A', ..] => (TuiKeyEvent::from(TuiKeyCode::Up), 3),
                [0x1b, b'[' | b'O', b'B', ..] => (TuiKeyEvent::from(TuiKeyCode::Down), 3),
                [0x1b, b'[' | b'O', b'C', ..] => (TuiKeyEvent::from(TuiKeyCode::Right), 3),
                [0x1b, b'[' | b'O', b'D', ..] => (TuiKeyEvent::from(TuiKeyCode::Left), 3),
                [0x1b, b'[' | b'O', b'H', ..] => (TuiKeyEvent::from(TuiKeyCode::Home), 3),
                [0x1b, b'[' | b'O', b'F', ..] => (TuiKeyEvent::from(TuiKeyCode::End), 3),
                [0x1b, b'[', b'3', b'~', ..] => (TuiKeyEvent::from(TuiKeyCode::Delete), 4),
                [0x1b, b'[', b'5', b'~', ..] => (TuiKeyEvent::from(TuiKeyCode::PageUp), 4),
                [0x1b, b'[', b'6', b'~', ..] => (TuiKeyEvent::from(TuiKeyCode::PageDown), 4),
                [0x1b, b'[', ..] if !slice.starts_with(b"\x1b[<") => {
                    offset += Option::<usize>::from(CsiInput(slice))?;
                    continue;
                }
                [0x1b, b'[', ..] => return None,
                [0x1b, b'O', _, ..] => {
                    offset += 3;
                    continue;
                }
                [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                    let mut event = from_ascii(*byte)?;
                    event.alt = true;
                    (event, 2)
                }
                [0x1b, ..] => (TuiKeyEvent::from(TuiKeyCode::Esc), 1),
                [0x7f, ..] | [0x08, ..] => (TuiKeyEvent::from(TuiKeyCode::Backspace), 1),
                [b'\r', ..] | [b'\n', ..] => (TuiKeyEvent::from(TuiKeyCode::Enter), 1),
                [b'\t', ..] => (TuiKeyEvent::from(TuiKeyCode::Tab), 1),
                [byte, ..] if *byte < 0x80 => (from_ascii(*byte)?, 1),
                _ => {
                    let valid = match str::from_utf8(slice) {
                        Ok(text) => text,
                        Err(err) if err.valid_up_to() > 0 => {
                            str::from_utf8(&slice[..err.valid_up_to()]).ok()?
                        }
                        Err(_) => return None,
                    };
                    let ch = valid.chars().next()?;
                    (TuiKeyEvent::from(ch), ch.len_utf8())
                }
            };
            return Some((event, offset + consumed));
        }
        None
    }
}

impl From<RawKeyInput<'_>> for bool {
    fn from(input: RawKeyInput<'_>) -> Self {
        let bytes = input.0;
        bytes.first().is_some_and(|b| *b >= 0x80)
            && matches!(str::from_utf8(bytes), Err(e) if e.valid_up_to() == 0 && e.error_len().is_none())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "runtime")]
    use bevy_input::keyboard::KeyCode;

    use super::*;
    #[cfg(feature = "runtime")]
    use crate::input::DecodedKey;

    #[test]
    fn raw_key_parser_decodes_arrows_ctrl_and_csi_u() {
        let parse_raw = |bytes: &[u8]| Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes));
        assert_eq!(
            parse_raw(b"\x1b[A"),
            Some((TuiKeyEvent::from(TuiKeyCode::Up), 3))
        );
        let (ctrl_c, consumed) = parse_raw(b"\x03").unwrap();
        assert_eq!(consumed, 1);
        assert!(
            ctrl_c.code == TuiKeyCode::Char && ctrl_c.ch == Some('c') && ctrl_c.ctrl && !ctrl_c.alt
        );
        let (csi_c, csi_len) = parse_raw(b"\x1b[99;5u").unwrap();
        assert_eq!(csi_len, 7);
        assert!(
            csi_c.code == TuiKeyCode::Char && csi_c.ch == Some('c') && csi_c.ctrl && !csi_c.alt
        );

        assert_eq!(
            parse_raw(b"\r\r"),
            Some((TuiKeyEvent::from(TuiKeyCode::Enter), 1))
        );
        assert_eq!(
            parse_raw(b"\n!"),
            Some((TuiKeyEvent::from(TuiKeyCode::Enter), 1))
        );
        assert_eq!(
            parse_raw(b"\t!"),
            Some((TuiKeyEvent::from(TuiKeyCode::Tab), 1))
        );
        assert_eq!(
            parse_raw(b"\x7f!"),
            Some((TuiKeyEvent::from(TuiKeyCode::Backspace), 1))
        );
        assert_eq!(
            parse_raw(b"\x08!"),
            Some((TuiKeyEvent::from(TuiKeyCode::Backspace), 1))
        );
        assert_eq!(
            parse_raw(b"\x1b "),
            Some((TuiKeyEvent::from(TuiKeyCode::Esc), 1))
        );
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn decodes_ctrl_chords_shifted_split_symbols_arrows_and_sgr_mouse() {
        let leader = DecodedKey::try_from(b"\x02".as_slice()).unwrap();
        assert_eq!(
            (leader.key, leader.ctrl, leader.shift),
            (KeyCode::KeyB, true, false)
        );
        let vsplit = DecodedKey::try_from(b"%".as_slice()).unwrap();
        assert_eq!((vsplit.key, vsplit.shift), (KeyCode::Digit5, true));
        let hsplit = DecodedKey::try_from(b"\"".as_slice()).unwrap();
        assert_eq!((hsplit.key, hsplit.shift), (KeyCode::Quote, true));
        let left = DecodedKey::try_from(b"\x1b[D".as_slice()).unwrap();
        assert_eq!((left.key, left.consumed), (KeyCode::ArrowLeft, 3));
        let click = MouseEvent::try_from(b"\x1b[<0;12;5M".as_slice()).unwrap();
        assert_eq!(
            (click.button, click.col, click.row, click.pressed),
            (0, 12, 5, true)
        );
        let super_shift_z = DecodedKey::try_from(b"\x1b[122;10u".as_slice()).unwrap();
        assert_eq!(
            (
                super_shift_z.key,
                super_shift_z.super_key,
                super_shift_z.shift
            ),
            (KeyCode::KeyZ, true, true)
        );
        let ctrl_c = DecodedKey::try_from(b"\x1b[99;5u".as_slice()).unwrap();
        assert_eq!(ctrl_c.pty_bytes(b"\x1b[99;5u"), vec![0x03]);
    }

    #[test]
    fn rejects_non_csi_u_and_consumes_unrecognized_csi_sequences_cleanly() {
        let parse_raw = |bytes: &[u8]| Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(bytes));
        assert_eq!(parse_raw(b"\x1b[1;5Cu"), Some((TuiKeyEvent::from('u'), 7)));
        assert_eq!(parse_raw(b"\x1b[1;5C"), None);
        assert_eq!(parse_raw(b"\x1b[200~"), None);
        assert_eq!(parse_raw(b"\x1b[99;0u"), None);
        assert_eq!(parse_raw(b"\x1b[99;u"), None);
        assert_eq!(parse_raw(b"\x1b[113;9u"), None);
        assert_eq!(parse_raw(b"\x1b[99;9u"), None);
        assert_eq!(parse_raw(b"\x1b[200~x"), Some((TuiKeyEvent::from('x'), 7)));
        assert_eq!(
            Option::<(u32, u32, usize)>::from(CsiInput(b"\x1b[1;5Cu")),
            None
        );
        assert_eq!(Option::<usize>::from(CsiInput(b"\x1b[1;5C")), Some(6));
    }

    #[cfg(feature = "runtime")]
    #[test]
    fn decoded_key_and_modal_byte_reject_malformed_csi_u_and_decode_kitty_keys() {
        assert_eq!(DecodedKey::try_from(b"\x1b[1;5Cu".as_slice()).ok(), None);
        assert_eq!(DecodedKey::try_from(b"\x1b[1;5C".as_slice()).ok(), None);
        assert_eq!(DecodedKey::try_from(b"\x1b[99;0u".as_slice()).ok(), None);
        assert_eq!(DecodedKey::try_from(b"\x1b[99;u".as_slice()).ok(), None);
        assert_eq!(
            Option::<(u8, usize)>::from(CsiInput(b"\x1b[27u")),
            Some((0x1b, 5))
        );
        assert_eq!(
            Option::<(u8, usize)>::from(CsiInput(b"\x1b[110;5u")),
            Some((0x0e, 8))
        );
        assert_eq!(
            Option::<(u8, usize)>::from(CsiInput(b"\x1b[112;5u")),
            Some((0x10, 8))
        );
        assert_eq!(
            Option::<(u8, usize)>::from(CsiInput(b"\x1b[117;5u")),
            Some((0x15, 8))
        );
        assert_eq!(Option::<(u8, usize)>::from(CsiInput(b"\x1b[1;5Cu")), None);
    }

    #[test]
    fn parse_raw_decodes_valid_utf8_prefix_before_incomplete_trailing_sequence() {
        let mut chunk = "日本".as_bytes().to_vec();
        chunk.extend_from_slice(&[0xe8, 0xaa]);
        assert_eq!(
            Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(&chunk)),
            Some((TuiKeyEvent::from('日'), 3))
        );
        assert_eq!(
            Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(&chunk[3..])),
            Some((TuiKeyEvent::from('本'), 3))
        );
        assert_eq!(
            Option::<(TuiKeyEvent, usize)>::from(RawKeyInput(&chunk[6..])),
            None
        );
        assert!(bool::from(RawKeyInput(&chunk[6..])));
        assert!(!bool::from(RawKeyInput(b"\xff")));
    }
}
