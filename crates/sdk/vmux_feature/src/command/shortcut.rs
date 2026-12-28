use std::fmt;
use std::str::FromStr;

use bevy_input::keyboard::KeyCode;
use vmux_api::input::{ClaimedKey, KeyModifiers, KeyStroke};
#[cfg(not(target_os = "ios"))]
use vmux_ecs::input::NativeKey;

pub use context::{KeyContext, When};
pub use keymap::{
    Binding, ChordLookup, ChordMatch, Keymap, KeymapConflict, KeymapTable, KeymapView, Source,
};

mod context;
mod keymap;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl From<Modifiers> for KeyModifiers {
    fn from(modifiers: Modifiers) -> Self {
        Self {
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            super_key: modifiers.super_key,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub key: KeyCode,
    pub modifiers: Modifiers,
}

#[cfg(not(target_os = "ios"))]
impl From<NativeKey> for KeyCombo {
    fn from(value: NativeKey) -> Self {
        Self::from(&value)
    }
}

#[cfg(not(target_os = "ios"))]
impl From<&NativeKey> for KeyCombo {
    fn from(value: &NativeKey) -> Self {
        Self {
            key: value.key,
            modifiers: Modifiers {
                ctrl: value.modifiers.ctrl,
                alt: value.modifiers.alt,
                shift: value.modifiers.shift,
                super_key: value.modifiers.super_key,
            },
        }
    }
}

impl KeyCombo {
    pub fn parse(value: &str) -> Option<Self> {
        value.parse().ok()
    }

    pub fn display(&self) -> String {
        self.to_string()
    }

    pub fn code(&self) -> String {
        format!("{:?}", self.key)
    }

    pub fn key_label(&self) -> String {
        KeyLabel(self.key).to_string()
    }

    pub fn from_stroke(stroke: &KeyStroke) -> Option<Self> {
        Self::try_from(stroke).ok()
    }

    pub fn is_bare_escape(&self) -> bool {
        self.key == KeyCode::Escape
            && !self.modifiers.ctrl
            && !self.modifiers.alt
            && !self.modifiers.super_key
    }

    pub fn dismisses_command_bar(&self) -> bool {
        self.is_bare_escape()
            || (self.key == KeyCode::KeyC
                && self.modifiers.ctrl
                && !self.modifiers.shift
                && !self.modifiers.alt
                && !self.modifiers.super_key)
    }

    pub fn claimed(&self, command: &str) -> Option<ClaimedKey> {
        ClaimedCombo::try_from((*self, command))
            .ok()
            .map(|claimed| claimed.0)
    }

    fn chord_second_after(&self, prefix: &KeyCombo) -> KeyCombo {
        let mut second = *self;
        second.modifiers.ctrl &= !prefix.modifiers.ctrl;
        second.modifiers.alt &= !prefix.modifiers.alt;
        second.modifiers.super_key &= !prefix.modifiers.super_key;
        second
    }
}

impl FromStr for KeyCombo {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut modifiers = Modifiers::default();
        let mut key = None;
        for part in value.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "shift" => modifiers.shift = true,
                "alt" | "option" => modifiers.alt = true,
                "super" | "cmd" | "command" | "meta" | "cmdorctrl" => {
                    modifiers.super_key = true;
                }
                _ => {
                    if key.is_some() {
                        return Err(());
                    }
                    let resolved = ResolvedKey::parse(part).ok_or(())?;
                    key = Some(resolved.key);
                    modifiers.shift |= resolved.implicit_shift;
                }
            }
        }
        Ok(Self {
            key: key.ok_or(())?,
            modifiers,
        })
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.ctrl {
            f.write_str("\u{2303}")?;
        }
        if self.modifiers.alt {
            f.write_str("\u{2325}")?;
        }
        if self.modifiers.shift {
            f.write_str("\u{21e7}")?;
        }
        if self.modifiers.super_key {
            f.write_str("\u{2318}")?;
        }
        KeyLabel(self.key).fmt(f)
    }
}

struct ClaimedCombo(ClaimedKey);

impl TryFrom<(KeyCombo, &str)> for ClaimedCombo {
    type Error = ();

    fn try_from((combo, command): (KeyCombo, &str)) -> Result<Self, Self::Error> {
        let mods = KeyModifiers::from(combo.modifiers);
        let is_text_input = !(mods.ctrl || mods.alt || mods.super_key)
            && !matches!(
                combo.key,
                KeyCode::Backspace
                    | KeyCode::CapsLock
                    | KeyCode::Delete
                    | KeyCode::End
                    | KeyCode::Enter
                    | KeyCode::Escape
                    | KeyCode::Home
                    | KeyCode::Insert
                    | KeyCode::PageDown
                    | KeyCode::PageUp
                    | KeyCode::Tab
                    | KeyCode::ArrowDown
                    | KeyCode::ArrowLeft
                    | KeyCode::ArrowRight
                    | KeyCode::ArrowUp
                    | KeyCode::F1
                    | KeyCode::F2
                    | KeyCode::F3
                    | KeyCode::F4
                    | KeyCode::F5
                    | KeyCode::F6
                    | KeyCode::F7
                    | KeyCode::F8
                    | KeyCode::F9
                    | KeyCode::F10
                    | KeyCode::F11
                    | KeyCode::F12
            );
        if is_text_input {
            return Err(());
        }
        Ok(Self(ClaimedKey {
            code: combo.code(),
            mods: KeyModifiers::from(combo.modifiers),
            command: command.to_string(),
        }))
    }
}

impl TryFrom<&KeyStroke> for KeyCombo {
    type Error = ();

    fn try_from(stroke: &KeyStroke) -> Result<Self, Self::Error> {
        if stroke.is_modifier_key() {
            return Err(());
        }
        let KeyCodeName(key) = KeyCodeName::try_from(stroke.code.as_str())?;
        Ok(Self {
            key,
            modifiers: Modifiers {
                ctrl: stroke.mods.ctrl,
                shift: stroke.mods.shift,
                alt: stroke.mods.alt,
                super_key: stroke.mods.super_key,
            },
        })
    }
}

struct KeyLabel(KeyCode);

impl fmt::Display for KeyLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            KeyCode::ArrowDown => f.write_str("↓"),
            KeyCode::ArrowLeft => f.write_str("←"),
            KeyCode::ArrowRight => f.write_str("→"),
            KeyCode::ArrowUp => f.write_str("↑"),
            KeyCode::Backquote => f.write_str("`"),
            KeyCode::Backslash => f.write_str("\\"),
            KeyCode::Backspace => f.write_str("⌫"),
            KeyCode::BracketLeft => f.write_str("["),
            KeyCode::BracketRight => f.write_str("]"),
            KeyCode::Comma => f.write_str(","),
            KeyCode::Delete => f.write_str("⌦"),
            KeyCode::Enter => f.write_str("↩"),
            KeyCode::Equal => f.write_str("="),
            KeyCode::Escape => f.write_str("Esc"),
            KeyCode::Minus => f.write_str("-"),
            KeyCode::Period => f.write_str("."),
            KeyCode::Quote => f.write_str("'"),
            KeyCode::Semicolon => f.write_str(";"),
            KeyCode::Slash => f.write_str("/"),
            KeyCode::Space => f.write_str("Space"),
            KeyCode::Tab => f.write_str("⇥"),
            other => {
                let debug = format!("{other:?}");
                let trimmed = debug
                    .strip_prefix("Key")
                    .or_else(|| debug.strip_prefix("Digit"))
                    .unwrap_or(&debug);
                f.write_str(trimmed)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shortcut {
    Direct(KeyCombo),
    Chord(KeyCombo, KeyCombo),
}

impl Shortcut {
    pub fn display(&self) -> String {
        match self {
            Self::Direct(combo) => combo.display(),
            Self::Chord(prefix, second) => format!("{}, {}", prefix.display(), second.display()),
        }
    }
}

pub struct ResolvedKey {
    pub key: KeyCode,
    pub implicit_shift: bool,
}

impl ResolvedKey {
    pub fn parse(value: &str) -> Option<Self> {
        Self::try_from(value).ok()
    }
}

impl TryFrom<&str> for ResolvedKey {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if let Ok(KeyCodeName(key)) = KeyCodeName::try_from(value) {
            return Ok(Self {
                key,
                implicit_shift: false,
            });
        }
        let mut chars = value.chars();
        let character = chars.next().ok_or(())?;
        if chars.next().is_some() {
            return Err(());
        }
        Self::try_from(character)
    }
}

impl TryFrom<char> for ResolvedKey {
    type Error = ();

    fn try_from(character: char) -> Result<Self, Self::Error> {
        let (key, implicit_shift) = match character {
            'a'..='z' => (
                KeyCodeName::try_from(format!("Key{}", character.to_ascii_uppercase()).as_str())?.0,
                false,
            ),
            'A'..='Z' => (
                KeyCodeName::try_from(format!("Key{character}").as_str())?.0,
                true,
            ),
            '0'..='9' => (
                KeyCodeName::try_from(format!("Digit{character}").as_str())?.0,
                false,
            ),
            ')' => (KeyCode::Digit0, true),
            '!' => (KeyCode::Digit1, true),
            '@' => (KeyCode::Digit2, true),
            '#' => (KeyCode::Digit3, true),
            '$' => (KeyCode::Digit4, true),
            '%' => (KeyCode::Digit5, true),
            '^' => (KeyCode::Digit6, true),
            '&' => (KeyCode::Digit7, true),
            '*' => (KeyCode::Digit8, true),
            '(' => (KeyCode::Digit9, true),
            '-' => (KeyCode::Minus, false),
            '_' => (KeyCode::Minus, true),
            '=' => (KeyCode::Equal, false),
            '/' => (KeyCode::Slash, false),
            '?' => (KeyCode::Slash, true),
            '.' => (KeyCode::Period, false),
            '>' => (KeyCode::Period, true),
            ',' => (KeyCode::Comma, false),
            '<' => (KeyCode::Comma, true),
            ';' => (KeyCode::Semicolon, false),
            ':' => (KeyCode::Semicolon, true),
            '\'' => (KeyCode::Quote, false),
            '"' => (KeyCode::Quote, true),
            '[' => (KeyCode::BracketLeft, false),
            '{' => (KeyCode::BracketLeft, true),
            ']' => (KeyCode::BracketRight, false),
            '}' => (KeyCode::BracketRight, true),
            '\\' => (KeyCode::Backslash, false),
            '|' => (KeyCode::Backslash, true),
            '`' => (KeyCode::Backquote, false),
            '~' => (KeyCode::Backquote, true),
            ' ' => (KeyCode::Space, false),
            _ => return Err(()),
        };
        Ok(Self {
            key,
            implicit_shift,
        })
    }
}

struct KeyCodeName(KeyCode);

impl TryFrom<&str> for KeyCodeName {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let key = match value {
            "Backquote" => KeyCode::Backquote,
            "Backslash" => KeyCode::Backslash,
            "BracketLeft" => KeyCode::BracketLeft,
            "BracketRight" => KeyCode::BracketRight,
            "Comma" => KeyCode::Comma,
            "Digit0" => KeyCode::Digit0,
            "Digit1" => KeyCode::Digit1,
            "Digit2" => KeyCode::Digit2,
            "Digit3" => KeyCode::Digit3,
            "Digit4" => KeyCode::Digit4,
            "Digit5" => KeyCode::Digit5,
            "Digit6" => KeyCode::Digit6,
            "Digit7" => KeyCode::Digit7,
            "Digit8" => KeyCode::Digit8,
            "Digit9" => KeyCode::Digit9,
            "Equal" => KeyCode::Equal,
            "IntlBackslash" => KeyCode::IntlBackslash,
            "IntlRo" => KeyCode::IntlRo,
            "IntlYen" => KeyCode::IntlYen,
            "KeyA" => KeyCode::KeyA,
            "KeyB" => KeyCode::KeyB,
            "KeyC" => KeyCode::KeyC,
            "KeyD" => KeyCode::KeyD,
            "KeyE" => KeyCode::KeyE,
            "KeyF" => KeyCode::KeyF,
            "KeyG" => KeyCode::KeyG,
            "KeyH" => KeyCode::KeyH,
            "KeyI" => KeyCode::KeyI,
            "KeyJ" => KeyCode::KeyJ,
            "KeyK" => KeyCode::KeyK,
            "KeyL" => KeyCode::KeyL,
            "KeyM" => KeyCode::KeyM,
            "KeyN" => KeyCode::KeyN,
            "KeyO" => KeyCode::KeyO,
            "KeyP" => KeyCode::KeyP,
            "KeyQ" => KeyCode::KeyQ,
            "KeyR" => KeyCode::KeyR,
            "KeyS" => KeyCode::KeyS,
            "KeyT" => KeyCode::KeyT,
            "KeyU" => KeyCode::KeyU,
            "KeyV" => KeyCode::KeyV,
            "KeyW" => KeyCode::KeyW,
            "KeyX" => KeyCode::KeyX,
            "KeyY" => KeyCode::KeyY,
            "KeyZ" => KeyCode::KeyZ,
            "Minus" => KeyCode::Minus,
            "Period" => KeyCode::Period,
            "Quote" => KeyCode::Quote,
            "Semicolon" => KeyCode::Semicolon,
            "Slash" => KeyCode::Slash,
            "Backspace" => KeyCode::Backspace,
            "CapsLock" => KeyCode::CapsLock,
            "Enter" => KeyCode::Enter,
            "Space" => KeyCode::Space,
            "Tab" => KeyCode::Tab,
            "Delete" => KeyCode::Delete,
            "End" => KeyCode::End,
            "Home" => KeyCode::Home,
            "Insert" => KeyCode::Insert,
            "PageDown" => KeyCode::PageDown,
            "PageUp" => KeyCode::PageUp,
            "ArrowDown" => KeyCode::ArrowDown,
            "ArrowLeft" => KeyCode::ArrowLeft,
            "ArrowRight" => KeyCode::ArrowRight,
            "ArrowUp" => KeyCode::ArrowUp,
            "Escape" => KeyCode::Escape,
            "F1" => KeyCode::F1,
            "F2" => KeyCode::F2,
            "F3" => KeyCode::F3,
            "F4" => KeyCode::F4,
            "F5" => KeyCode::F5,
            "F6" => KeyCode::F6,
            "F7" => KeyCode::F7,
            "F8" => KeyCode::F8,
            "F9" => KeyCode::F9,
            "F10" => KeyCode::F10,
            "F11" => KeyCode::F11,
            "F12" => KeyCode::F12,
            _ => return Err(()),
        };
        Ok(Self(key))
    }
}
