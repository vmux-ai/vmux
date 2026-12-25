use bevy_input::keyboard::KeyCode;
use vmux_api::input::{ClaimedKey, KeyModifiers};

pub use context::{KeyContext, When};
pub use keymap::{Binding, ChordLookup, ChordMatch, Keymap, KeymapTable, KeymapView, Source};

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

#[cfg(feature = "host")]
impl From<vmux_ecs::input::NativeKey> for KeyCombo {
    fn from(value: vmux_ecs::input::NativeKey) -> Self {
        Self::from(&value)
    }
}

#[cfg(feature = "host")]
impl From<&vmux_ecs::input::NativeKey> for KeyCombo {
    fn from(value: &vmux_ecs::input::NativeKey) -> Self {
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
                        return None;
                    }
                    let resolved = ResolvedKey::parse(part)?;
                    key = Some(resolved.key);
                    modifiers.shift |= resolved.implicit_shift;
                }
            }
        }
        Some(Self {
            key: key?,
            modifiers,
        })
    }

    pub fn display(&self) -> String {
        let mut label = String::new();
        if self.modifiers.ctrl {
            label.push('\u{2303}');
        }
        if self.modifiers.alt {
            label.push('\u{2325}');
        }
        if self.modifiers.shift {
            label.push('\u{21e7}');
        }
        if self.modifiers.super_key {
            label.push('\u{2318}');
        }
        label.push_str(&Self::label(self.key));
        label
    }

    pub fn code(&self) -> String {
        self.web_code()
    }

    pub fn key_label(&self) -> String {
        Self::label(self.key)
    }

    pub fn from_stroke(stroke: &vmux_api::input::KeyStroke) -> Option<Self> {
        if stroke.is_modifier_key() {
            return None;
        }
        Some(Self {
            key: ResolvedKey::code(&stroke.code)?,
            modifiers: Modifiers {
                ctrl: stroke.mods.ctrl,
                shift: stroke.mods.shift,
                alt: stroke.mods.alt,
                super_key: stroke.mods.super_key,
            },
        })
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
        if self.is_text_input() {
            return None;
        }
        Some(ClaimedKey {
            code: self.web_code(),
            mods: KeyModifiers::from(self.modifiers),
            command: command.to_string(),
        })
    }

    fn is_text_input(&self) -> bool {
        if KeyModifiers::from(self.modifiers).has_chord() {
            return false;
        }
        !matches!(
            self.key,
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
        )
    }

    fn web_code(&self) -> String {
        format!("{:?}", self.key)
    }

    fn chord_second_after(&self, prefix: &KeyCombo) -> KeyCombo {
        let mut second = *self;
        second.modifiers.ctrl &= !prefix.modifiers.ctrl;
        second.modifiers.alt &= !prefix.modifiers.alt;
        second.modifiers.super_key &= !prefix.modifiers.super_key;
        second
    }

    fn label(key: KeyCode) -> String {
        match key {
            KeyCode::ArrowDown => "↓".to_string(),
            KeyCode::ArrowLeft => "←".to_string(),
            KeyCode::ArrowRight => "→".to_string(),
            KeyCode::ArrowUp => "↑".to_string(),
            KeyCode::Backquote => "`".to_string(),
            KeyCode::Backslash => "\\".to_string(),
            KeyCode::Backspace => "⌫".to_string(),
            KeyCode::BracketLeft => "[".to_string(),
            KeyCode::BracketRight => "]".to_string(),
            KeyCode::Comma => ",".to_string(),
            KeyCode::Delete => "⌦".to_string(),
            KeyCode::Enter => "↩".to_string(),
            KeyCode::Equal => "=".to_string(),
            KeyCode::Escape => "Esc".to_string(),
            KeyCode::Minus => "-".to_string(),
            KeyCode::Period => ".".to_string(),
            KeyCode::Quote => "'".to_string(),
            KeyCode::Semicolon => ";".to_string(),
            KeyCode::Slash => "/".to_string(),
            KeyCode::Space => "Space".to_string(),
            KeyCode::Tab => "⇥".to_string(),
            _ => {
                let debug = format!("{key:?}");
                debug
                    .strip_prefix("Key")
                    .or_else(|| debug.strip_prefix("Digit"))
                    .unwrap_or(&debug)
                    .to_string()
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
        if let Some(key) = Self::code(value) {
            return Some(Self {
                key,
                implicit_shift: false,
            });
        }

        let mut chars = value.chars();
        let character = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Self::literal(character)
    }

    fn literal(character: char) -> Option<Self> {
        let (key, implicit_shift) = match character {
            'a'..='z' => (
                Self::code(&format!("Key{}", character.to_ascii_uppercase()))?,
                false,
            ),
            'A'..='Z' => (Self::code(&format!("Key{character}"))?, true),
            '0'..='9' => (Self::code(&format!("Digit{character}"))?, false),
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
            _ => return None,
        };
        Some(Self {
            key,
            implicit_shift,
        })
    }

    fn code(value: &str) -> Option<KeyCode> {
        match value {
            "Backquote" => Some(KeyCode::Backquote),
            "Backslash" => Some(KeyCode::Backslash),
            "BracketLeft" => Some(KeyCode::BracketLeft),
            "BracketRight" => Some(KeyCode::BracketRight),
            "Comma" => Some(KeyCode::Comma),
            "Digit0" => Some(KeyCode::Digit0),
            "Digit1" => Some(KeyCode::Digit1),
            "Digit2" => Some(KeyCode::Digit2),
            "Digit3" => Some(KeyCode::Digit3),
            "Digit4" => Some(KeyCode::Digit4),
            "Digit5" => Some(KeyCode::Digit5),
            "Digit6" => Some(KeyCode::Digit6),
            "Digit7" => Some(KeyCode::Digit7),
            "Digit8" => Some(KeyCode::Digit8),
            "Digit9" => Some(KeyCode::Digit9),
            "Equal" => Some(KeyCode::Equal),
            "IntlBackslash" => Some(KeyCode::IntlBackslash),
            "IntlRo" => Some(KeyCode::IntlRo),
            "IntlYen" => Some(KeyCode::IntlYen),
            "KeyA" => Some(KeyCode::KeyA),
            "KeyB" => Some(KeyCode::KeyB),
            "KeyC" => Some(KeyCode::KeyC),
            "KeyD" => Some(KeyCode::KeyD),
            "KeyE" => Some(KeyCode::KeyE),
            "KeyF" => Some(KeyCode::KeyF),
            "KeyG" => Some(KeyCode::KeyG),
            "KeyH" => Some(KeyCode::KeyH),
            "KeyI" => Some(KeyCode::KeyI),
            "KeyJ" => Some(KeyCode::KeyJ),
            "KeyK" => Some(KeyCode::KeyK),
            "KeyL" => Some(KeyCode::KeyL),
            "KeyM" => Some(KeyCode::KeyM),
            "KeyN" => Some(KeyCode::KeyN),
            "KeyO" => Some(KeyCode::KeyO),
            "KeyP" => Some(KeyCode::KeyP),
            "KeyQ" => Some(KeyCode::KeyQ),
            "KeyR" => Some(KeyCode::KeyR),
            "KeyS" => Some(KeyCode::KeyS),
            "KeyT" => Some(KeyCode::KeyT),
            "KeyU" => Some(KeyCode::KeyU),
            "KeyV" => Some(KeyCode::KeyV),
            "KeyW" => Some(KeyCode::KeyW),
            "KeyX" => Some(KeyCode::KeyX),
            "KeyY" => Some(KeyCode::KeyY),
            "KeyZ" => Some(KeyCode::KeyZ),
            "Minus" => Some(KeyCode::Minus),
            "Period" => Some(KeyCode::Period),
            "Quote" => Some(KeyCode::Quote),
            "Semicolon" => Some(KeyCode::Semicolon),
            "Slash" => Some(KeyCode::Slash),
            "Backspace" => Some(KeyCode::Backspace),
            "CapsLock" => Some(KeyCode::CapsLock),
            "Enter" => Some(KeyCode::Enter),
            "Space" => Some(KeyCode::Space),
            "Tab" => Some(KeyCode::Tab),
            "Delete" => Some(KeyCode::Delete),
            "End" => Some(KeyCode::End),
            "Home" => Some(KeyCode::Home),
            "Insert" => Some(KeyCode::Insert),
            "PageDown" => Some(KeyCode::PageDown),
            "PageUp" => Some(KeyCode::PageUp),
            "ArrowDown" => Some(KeyCode::ArrowDown),
            "ArrowLeft" => Some(KeyCode::ArrowLeft),
            "ArrowRight" => Some(KeyCode::ArrowRight),
            "ArrowUp" => Some(KeyCode::ArrowUp),
            "Escape" => Some(KeyCode::Escape),
            "F1" => Some(KeyCode::F1),
            "F2" => Some(KeyCode::F2),
            "F3" => Some(KeyCode::F3),
            "F4" => Some(KeyCode::F4),
            "F5" => Some(KeyCode::F5),
            "F6" => Some(KeyCode::F6),
            "F7" => Some(KeyCode::F7),
            "F8" => Some(KeyCode::F8),
            "F9" => Some(KeyCode::F9),
            "F10" => Some(KeyCode::F10),
            "F11" => Some(KeyCode::F11),
            "F12" => Some(KeyCode::F12),
            _ => None,
        }
    }
}
