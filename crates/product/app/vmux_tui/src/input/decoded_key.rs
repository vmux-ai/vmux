use bevy_input::keyboard::KeyCode;

use super::CsiInput;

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
pub struct DecodedKey {
    pub key: KeyCode,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
    pub consumed: usize,
    pub(super) csi_byte: Option<u8>,
}

const SHIFTED_ASCII: &[(u8, KeyCode)] = &[
    (b'!', KeyCode::Digit1),
    (b'%', KeyCode::Digit5),
    (b'"', KeyCode::Quote),
    (b'&', KeyCode::Digit7),
    (b'{', KeyCode::BracketLeft),
    (b'}', KeyCode::BracketRight),
    (b'<', KeyCode::Comma),
    (b'>', KeyCode::Period),
    (b':', KeyCode::Semicolon),
];

impl From<(KeyCode, usize)> for DecodedKey {
    fn from((key, consumed): (KeyCode, usize)) -> Self {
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
}

impl TryFrom<u8> for DecodedKey {
    type Error = ();

    fn try_from(byte: u8) -> Result<Self, ()> {
        match byte {
            0x01..=0x1a if !matches!(byte, b'\t' | b'\r' | b'\n') => Ok(Self {
                ctrl: true,
                ..Self::from((LETTERS[(byte - 1) as usize], 1))
            }),
            b'a'..=b'z' => Ok(Self::from((LETTERS[(byte - b'a') as usize], 1))),
            b'A'..=b'Z' => Ok(Self {
                shift: true,
                ..Self::from((LETTERS[(byte - b'A') as usize], 1))
            }),
            b'0'..=b'9' => Ok(Self::from((DIGITS[(byte - b'0') as usize], 1))),
            b'=' => Ok(Self::from((KeyCode::Equal, 1))),
            b'-' => Ok(Self::from((KeyCode::Minus, 1))),
            b'[' => Ok(Self::from((KeyCode::BracketLeft, 1))),
            b']' => Ok(Self::from((KeyCode::BracketRight, 1))),
            b'\'' => Ok(Self::from((KeyCode::Quote, 1))),
            b',' => Ok(Self::from((KeyCode::Comma, 1))),
            b'.' => Ok(Self::from((KeyCode::Period, 1))),
            b';' => Ok(Self::from((KeyCode::Semicolon, 1))),
            b' ' => Ok(Self::from((KeyCode::Space, 1))),
            b'\r' | b'\n' => Ok(Self::from((KeyCode::Enter, 1))),
            b'\t' => Ok(Self::from((KeyCode::Tab, 1))),
            0x7f | 0x08 => Ok(Self::from((KeyCode::Backspace, 1))),
            _ => SHIFTED_ASCII
                .iter()
                .find_map(|&(ch, code)| {
                    (ch == byte).then(|| Self {
                        shift: true,
                        ..Self::from((code, 1))
                    })
                })
                .ok_or(()),
        }
    }
}

impl TryFrom<&[u8]> for DecodedKey {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, ()> {
        if let Some((codepoint, mods, consumed)) =
            Option::<(u32, u32, usize)>::from(CsiInput(bytes))
            && let Ok(byte) = u8::try_from(codepoint)
        {
            let mut decoded = if byte == 0x1b {
                Self::from((KeyCode::Escape, consumed))
            } else if let Ok(parsed) = Self::try_from(byte) {
                parsed
            } else if (0x20..=0x7e).contains(&byte) {
                Self::from((KeyCode::Space, consumed))
            } else {
                return Err(());
            };
            decoded.shift |= (mods & 1) != 0;
            decoded.alt |= (mods & 2) != 0;
            decoded.ctrl |= (mods & 4) != 0;
            decoded.super_key |= (mods & 8) != 0;
            decoded.consumed = consumed;
            decoded.csi_byte = Some(byte);
            return Ok(decoded);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => Ok(Self::from((KeyCode::ArrowUp, 3))),
            [0x1b, b'[' | b'O', b'B', ..] => Ok(Self::from((KeyCode::ArrowDown, 3))),
            [0x1b, b'[' | b'O', b'C', ..] => Ok(Self::from((KeyCode::ArrowRight, 3))),
            [0x1b, b'[' | b'O', b'D', ..] => Ok(Self::from((KeyCode::ArrowLeft, 3))),
            [0x1b, b'[', ..] | [0x1b, b'O', _, ..] => Err(()),
            [0x1b, byte, ..] if byte.is_ascii_graphic() => {
                let mut inner = Self::try_from(*byte)?;
                inner.alt = true;
                inner.consumed = 2;
                Ok(inner)
            }
            [0x1b] => Ok(Self::from((KeyCode::Escape, 1))),
            [byte, ..] => Self::try_from(*byte),
            [] => Err(()),
        }
    }
}

impl DecodedKey {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        Self::try_from(bytes).ok()
    }
}
