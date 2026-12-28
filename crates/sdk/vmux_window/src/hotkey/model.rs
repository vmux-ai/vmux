use std::error::Error;
use std::fmt;
use std::str::FromStr;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::platform::hotkey::{NativeHotkeyHandle, PRIMARY_MODIFIER_IS_SUPER};

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HotkeyId(pub String);

impl From<&str> for HotkeyId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for HotkeyId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for HotkeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HotkeyModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Comma,
    Period,
    Slash,
    Semicolon,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Grave,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyChordParseError(pub String);

impl fmt::Display for HotkeyChordParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for HotkeyChordParseError {}

impl TryFrom<&str> for HotkeyKey {
    type Error = HotkeyChordParseError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let token = raw.trim();
        let lower = token.to_ascii_lowercase();
        let key = match lower.as_str() {
            "a" => Self::A,
            "b" => Self::B,
            "c" => Self::C,
            "d" => Self::D,
            "e" => Self::E,
            "f" => Self::F,
            "g" => Self::G,
            "h" => Self::H,
            "i" => Self::I,
            "j" => Self::J,
            "k" => Self::K,
            "l" => Self::L,
            "m" => Self::M,
            "n" => Self::N,
            "o" => Self::O,
            "p" => Self::P,
            "q" => Self::Q,
            "r" => Self::R,
            "s" => Self::S,
            "t" => Self::T,
            "u" => Self::U,
            "v" => Self::V,
            "w" => Self::W,
            "x" => Self::X,
            "y" => Self::Y,
            "z" => Self::Z,
            "0" | "digit0" => Self::Digit0,
            "1" | "digit1" => Self::Digit1,
            "2" | "digit2" => Self::Digit2,
            "3" | "digit3" => Self::Digit3,
            "4" | "digit4" => Self::Digit4,
            "5" | "digit5" => Self::Digit5,
            "6" | "digit6" => Self::Digit6,
            "7" | "digit7" => Self::Digit7,
            "8" | "digit8" => Self::Digit8,
            "9" | "digit9" => Self::Digit9,
            "f1" => Self::F1,
            "f2" => Self::F2,
            "f3" => Self::F3,
            "f4" => Self::F4,
            "f5" => Self::F5,
            "f6" => Self::F6,
            "f7" => Self::F7,
            "f8" => Self::F8,
            "f9" => Self::F9,
            "f10" => Self::F10,
            "f11" => Self::F11,
            "f12" => Self::F12,
            "space" => Self::Space,
            "enter" | "return" => Self::Enter,
            "escape" | "esc" => Self::Escape,
            "tab" => Self::Tab,
            "backspace" => Self::Backspace,
            "delete" | "del" => Self::Delete,
            "up" | "arrowup" => Self::Up,
            "down" | "arrowdown" => Self::Down,
            "left" | "arrowleft" => Self::Left,
            "right" | "arrowright" => Self::Right,
            "comma" | "," => Self::Comma,
            "period" | "." => Self::Period,
            "slash" | "/" => Self::Slash,
            "semicolon" | ";" => Self::Semicolon,
            "minus" | "-" => Self::Minus,
            "equal" | "=" => Self::Equal,
            "bracketleft" | "[" => Self::BracketLeft,
            "bracketright" | "]" => Self::BracketRight,
            "backslash" | "\\" => Self::Backslash,
            "grave" | "backquote" | "`" => Self::Grave,
            _ => {
                return Err(HotkeyChordParseError(format!(
                    "unknown hotkey key token `{token}`"
                )));
            }
        };
        Ok(key)
    }
}

impl fmt::Display for HotkeyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Digit0 => "0",
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Escape => "Escape",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Comma => "Comma",
            Self::Period => "Period",
            Self::Slash => "Slash",
            Self::Semicolon => "Semicolon",
            Self::Minus => "Minus",
            Self::Equal => "Equal",
            Self::BracketLeft => "BracketLeft",
            Self::BracketRight => "BracketRight",
            Self::Backslash => "Backslash",
            Self::Grave => "Grave",
        };
        f.write_str(label)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HotkeyChord {
    pub modifiers: HotkeyModifiers,
    pub key: HotkeyKey,
}

impl TryFrom<&str> for HotkeyChord {
    type Error = HotkeyChordParseError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(HotkeyChordParseError(
                "hotkey chord must not be empty".to_string(),
            ));
        }

        let mut modifiers = HotkeyModifiers::default();
        let mut parsed_key: Option<HotkeyKey> = None;

        for segment in trimmed.split('+') {
            let token = segment.trim();
            if token.is_empty() {
                return Err(HotkeyChordParseError(format!(
                    "hotkey chord `{raw}` contains an empty segment"
                )));
            }

            let lower = token.to_ascii_lowercase();
            match lower.as_str() {
                "shift" => {
                    if modifiers.shift {
                        return Err(HotkeyChordParseError(format!(
                            "duplicate Shift modifier in `{raw}`"
                        )));
                    }
                    modifiers.shift = true;
                }
                "ctrl" | "control" => {
                    if modifiers.control {
                        return Err(HotkeyChordParseError(format!(
                            "duplicate Control modifier in `{raw}`"
                        )));
                    }
                    modifiers.control = true;
                }
                "alt" | "option" | "opt" => {
                    if modifiers.alt {
                        return Err(HotkeyChordParseError(format!(
                            "duplicate Alt modifier in `{raw}`"
                        )));
                    }
                    modifiers.alt = true;
                }
                "super" | "meta" | "cmd" | "command" | "win" => {
                    if modifiers.super_key {
                        return Err(HotkeyChordParseError(format!(
                            "duplicate Super modifier in `{raw}`"
                        )));
                    }
                    modifiers.super_key = true;
                }
                "cmdorctrl" | "commandorcontrol" => {
                    if PRIMARY_MODIFIER_IS_SUPER {
                        if modifiers.super_key {
                            return Err(HotkeyChordParseError(format!(
                                "duplicate Super modifier in `{raw}`"
                            )));
                        }
                        modifiers.super_key = true;
                    } else {
                        if modifiers.control {
                            return Err(HotkeyChordParseError(format!(
                                "duplicate Control modifier in `{raw}`"
                            )));
                        }
                        modifiers.control = true;
                    }
                }
                _ => {
                    let key = HotkeyKey::try_from(token)?;
                    if parsed_key.is_some() {
                        return Err(HotkeyChordParseError(format!(
                            "hotkey chord `{raw}` specifies more than one key"
                        )));
                    }
                    parsed_key = Some(key);
                }
            }
        }

        let Some(key) = parsed_key else {
            return Err(HotkeyChordParseError(format!(
                "hotkey chord `{raw}` must specify a key"
            )));
        };

        Ok(Self { modifiers, key })
    }
}

impl FromStr for HotkeyChord {
    type Err = HotkeyChordParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::try_from(s)
    }
}

impl fmt::Display for HotkeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.control {
            f.write_str("Ctrl+")?;
        }
        if self.modifiers.alt {
            f.write_str("Alt+")?;
        }
        if self.modifiers.shift {
            f.write_str("Shift+")?;
        }
        if self.modifiers.super_key {
            f.write_str("Super+")?;
        }
        write!(f, "{}", self.key)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyRegistration {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
    pub active: bool,
}

#[derive(Component, Debug)]
pub struct HotkeyHandleGuard {
    native: Option<NativeHotkeyHandle>,
}

impl From<Option<NativeHotkeyHandle>> for HotkeyHandleGuard {
    fn from(native: Option<NativeHotkeyHandle>) -> Self {
        Self { native }
    }
}

impl TryFrom<(HotkeyChord, u32)> for HotkeyHandleGuard {
    type Error = String;

    fn try_from(spec: (HotkeyChord, u32)) -> Result<Self, Self::Error> {
        let handle = NativeHotkeyHandle::try_from(spec)?;
        Ok(Self {
            native: Some(handle),
        })
    }
}

impl Drop for HotkeyHandleGuard {
    fn drop(&mut self) {
        self.native.take();
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HotkeyBackend {
    #[default]
    Native,
    Headless,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterHotkeyRequest {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnregisterHotkeyRequest {
    pub id: HotkeyId,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyTriggered {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyRegistrationFailed {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
    pub reason: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectHotkeyPress {
    pub chord: HotkeyChord,
}
