use bevy::input::keyboard::KeyCode;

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
