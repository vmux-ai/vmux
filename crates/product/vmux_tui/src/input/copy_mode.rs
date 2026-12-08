use vmux_api::protocol::CopyModeKey;

use super::CsiInput;

pub(crate) struct CopyModeInput<'a>(pub(crate) &'a [u8]);

impl CopyModeInput<'_> {
    pub(crate) fn parse(self) -> Option<(CopyModeKey, usize)> {
        let bytes = self.0;
        if let Some((cp, mods, consumed)) = CsiInput(bytes).parse_csi_u() {
            let ctrl = (mods & 4) != 0;
            let alt = (mods & 2) != 0;
            let super_key = (mods & 8) != 0;
            if alt || super_key {
                return None;
            }
            let shift = (mods & 1) != 0;
            let byte = u8::try_from(cp).ok()?;
            let key = if ctrl {
                Self::ctrl_key(byte)?
            } else if byte == 0x1b {
                CopyModeKey::Exit
            } else {
                let effective = if shift && byte.is_ascii_lowercase() {
                    byte.to_ascii_uppercase()
                } else {
                    byte
                };
                Self::plain_byte(effective)?
            };
            return Some((key, consumed));
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => Some((CopyModeKey::Up, 3)),
            [0x1b, b'[' | b'O', b'B', ..] => Some((CopyModeKey::Down, 3)),
            [0x1b, b'[' | b'O', b'C', ..] => Some((CopyModeKey::Right, 3)),
            [0x1b, b'[' | b'O', b'D', ..] => Some((CopyModeKey::Left, 3)),
            [0x1b, b'[' | b'O', b'H', ..] => Some((CopyModeKey::LineStart, 3)),
            [0x1b, b'[' | b'O', b'F', ..] => Some((CopyModeKey::LineEnd, 3)),
            [0x1b, b'[', b'5', b'~', ..] => Some((CopyModeKey::PageUp, 4)),
            [0x1b, b'[', b'6', b'~', ..] => Some((CopyModeKey::PageDown, 4)),
            [0x1b] => Some((CopyModeKey::Exit, 1)),
            [0x1b, ..] => None,
            [0x03, ..] => Some((CopyModeKey::Exit, 1)),
            [0x15, ..] => Some((CopyModeKey::PageUp, 1)),
            [0x04, ..] => Some((CopyModeKey::PageDown, 1)),
            [byte, ..] => Some((Self::plain_byte(*byte)?, 1)),
            [] => None,
        }
    }

    fn ctrl_key(byte: u8) -> Option<CopyModeKey> {
        match byte.to_ascii_lowercase() {
            b'c' => Some(CopyModeKey::Exit),
            b'u' | b'b' => Some(CopyModeKey::PageUp),
            b'd' | b'f' => Some(CopyModeKey::PageDown),
            _ => None,
        }
    }

    fn plain_byte(byte: u8) -> Option<CopyModeKey> {
        match byte {
            b'q' => Some(CopyModeKey::Exit),
            b'y' | b'\r' | b'\n' => Some(CopyModeKey::Copy),
            b'v' | b' ' => Some(CopyModeKey::StartSelection),
            b'V' => Some(CopyModeKey::StartLineSelection),
            b'o' => Some(CopyModeKey::SwapSelectionEnds),
            b'h' => Some(CopyModeKey::Left),
            b'j' => Some(CopyModeKey::Down),
            b'k' => Some(CopyModeKey::Up),
            b'l' => Some(CopyModeKey::Right),
            b'0' => Some(CopyModeKey::LineStart),
            b'$' => Some(CopyModeKey::LineEnd),
            b'^' => Some(CopyModeKey::FirstNonBlank),
            b'w' => Some(CopyModeKey::WordForward),
            b'W' => Some(CopyModeKey::BigWordForward),
            b'b' => Some(CopyModeKey::WordBackward),
            b'B' => Some(CopyModeKey::BigWordBackward),
            b'e' => Some(CopyModeKey::WordEndForward),
            b'E' => Some(CopyModeKey::BigWordEndForward),
            b'g' => Some(CopyModeKey::Top),
            b'G' => Some(CopyModeKey::Bottom),
            b'H' => Some(CopyModeKey::ScreenTop),
            b'M' => Some(CopyModeKey::ScreenMiddle),
            b'L' => Some(CopyModeKey::ScreenBottom),
            b'{' => Some(CopyModeKey::PrevParagraph),
            b'}' => Some(CopyModeKey::NextParagraph),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_vi_and_kitty_copy_mode_keys() {
        assert_eq!(CopyModeInput(b"h").parse(), Some((CopyModeKey::Left, 1)));
        assert_eq!(
            CopyModeInput(b"v").parse(),
            Some((CopyModeKey::StartSelection, 1))
        );
        assert_eq!(
            CopyModeInput(b"V").parse(),
            Some((CopyModeKey::StartLineSelection, 1))
        );
        assert_eq!(CopyModeInput(b"y").parse(), Some((CopyModeKey::Copy, 1)));
        assert_eq!(
            CopyModeInput(b"\x1b[13u").parse(),
            Some((CopyModeKey::Copy, 5))
        );
        assert_eq!(
            CopyModeInput(b"\x1b[27u").parse(),
            Some((CopyModeKey::Exit, 5))
        );
        assert_eq!(
            CopyModeInput(b"\x1b[117;5u").parse(),
            Some((CopyModeKey::PageUp, 8))
        );
        assert_eq!(CopyModeInput(b"\x1b").parse(), Some((CopyModeKey::Exit, 1)));
        assert_eq!(CopyModeInput(b"\x1b[1~").parse(), None);
        assert_eq!(CopyModeInput(b"\x1b[1;5A").parse(), None);
        assert_eq!(CopyModeInput(b"\x1bj").parse(), None);
        assert_eq!(CopyModeInput(b"\x1bOP").parse(), None);
    }
}
