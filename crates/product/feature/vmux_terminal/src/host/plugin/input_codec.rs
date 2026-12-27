use bevy_input::keyboard::Key;
use bevy_input::prelude::KeyCode;
use vmux_api::input::KeyStroke;
use vmux_ecs::clipboard::Clipboard;
use vmux_feature::command::{KeyCombo, Modifiers};

pub(crate) struct BracketedPaste<'a>(pub(crate) &'a [u8]);

impl From<BracketedPaste<'_>> for Vec<u8> {
    fn from(paste: BracketedPaste<'_>) -> Self {
        let mut out = Vec::with_capacity(paste.0.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        let payload_start = out.len();
        for &byte in paste.0 {
            out.push(byte);
            while let Some(seq) = BracketedPaste::FORBIDDEN
                .iter()
                .find(|seq| out[payload_start..].ends_with(seq))
            {
                let next_len = out.len() - seq.len();
                out.truncate(next_len);
            }
        }
        out.extend_from_slice(b"\x1b[201~");
        out
    }
}

impl BracketedPaste<'_> {
    const CTRL_V: u8 = 0x16;
    const FORBIDDEN: [&'static [u8]; 4] = [b"\x1b[200~", b"\x1b[201~", b"\x9b200~", b"\x9b201~"];

    pub(super) fn from_clipboard() -> Option<Vec<u8>> {
        if let Some(p) = Clipboard::image_file_path() {
            return Some(Vec::from(BracketedPaste(p.as_bytes())));
        }
        let img = || vec![Self::CTRL_V];
        Clipboard::read_image_png().map(|_| img()).or_else(|| {
            Clipboard::read_text()
                .filter(|t| !t.is_empty())
                .map(|t| Vec::from(BracketedPaste(t.as_bytes())))
                .or_else(|| Clipboard::has_image().then(img))
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct KeyStrokeCodec<'a>(pub(super) &'a KeyStroke);

impl KeyStrokeCodec<'_> {
    pub(super) fn key(self) -> Key {
        match self.0.key.as_str() {
            "Enter" => Key::Enter,
            "Backspace" => Key::Backspace,
            "Tab" => Key::Tab,
            "Escape" | "Esc" => Key::Escape,
            " " | "Space" => Key::Space,
            "ArrowUp" => Key::ArrowUp,
            "ArrowDown" => Key::ArrowDown,
            "ArrowRight" => Key::ArrowRight,
            "ArrowLeft" => Key::ArrowLeft,
            "Home" => Key::Home,
            "End" => Key::End,
            "PageUp" => Key::PageUp,
            "PageDown" => Key::PageDown,
            "Delete" => Key::Delete,
            "Insert" => Key::Insert,
            _ => Key::Character(self.0.typed_text().into()),
        }
    }

    pub(super) fn shortcut(self) -> Option<KeyCombo> {
        if self.0.is_modifier_key() {
            return None;
        }
        let key = KeyCodeParser(&self.0.code).parse();
        if matches!(
            key,
            KeyCode::Unidentified(bevy_input::keyboard::NativeKeyCode::Unidentified)
        ) {
            return None;
        }
        Some(KeyCombo {
            key,
            modifiers: Modifiers {
                ctrl: self.0.mods.ctrl,
                shift: self.0.mods.shift,
                alt: self.0.mods.alt,
                super_key: self.0.mods.super_key,
            },
        })
    }

    pub(super) fn bytes(self) -> Vec<u8> {
        if self.0.is_modifier_key() {
            return Vec::new();
        }
        let key = self.key();
        Vec::from(KeyByteInput {
            key: &key,
            ctrl: self.0.mods.ctrl,
            alt: self.0.mods.alt,
            shift: self.0.mods.shift,
        })
    }
}

struct KeyByteInput<'a> {
    key: &'a Key,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl From<KeyByteInput<'_>> for Vec<u8> {
    fn from(input: KeyByteInput<'_>) -> Self {
        match input.key {
            Key::Character(s) => {
                if input.ctrl
                    && let Some(c) = s.chars().next().filter(char::is_ascii)
                {
                    let b = c.to_ascii_lowercase() as u8;
                    let code = match b {
                        b'a'..=b'z' => Some(b - b'a' + 1),
                        b'@' => Some(0x00),
                        b'[' => Some(0x1b),
                        b'\\' => Some(0x1c),
                        b']' => Some(0x1d),
                        b'^' => Some(0x1e),
                        b'_' => Some(0x1f),
                        _ => None,
                    };
                    if let Some(code) = code {
                        return if input.alt {
                            vec![0x1b, code]
                        } else {
                            vec![code]
                        };
                    }
                }
                if input.alt {
                    [b"\x1b".as_slice(), s.as_bytes()].concat()
                } else {
                    s.as_bytes().to_vec()
                }
            }
            Key::Enter => b"\r".to_vec(),
            Key::Backspace => vec![if input.ctrl { 0x08 } else { 0x7f }],
            Key::Tab => {
                if input.shift {
                    b"\x1b[Z".to_vec()
                } else {
                    b"\t".to_vec()
                }
            }
            Key::Escape => vec![0x1b],
            Key::Space => {
                if input.ctrl {
                    if input.alt { vec![0x1b, 0] } else { vec![0] }
                } else {
                    b" ".to_vec()
                }
            }
            Key::ArrowUp => b"\x1b[A".to_vec(),
            Key::ArrowDown => b"\x1b[B".to_vec(),
            Key::ArrowRight => b"\x1b[C".to_vec(),
            Key::ArrowLeft => b"\x1b[D".to_vec(),
            Key::Home => b"\x1b[H".to_vec(),
            Key::End => b"\x1b[F".to_vec(),
            Key::PageUp => b"\x1b[5~".to_vec(),
            Key::PageDown => b"\x1b[6~".to_vec(),
            Key::Delete => b"\x1b[3~".to_vec(),
            Key::Insert => b"\x1b[2~".to_vec(),
            _ => Vec::new(),
        }
    }
}

pub(super) struct KeyCodeParser<'a>(pub(super) &'a str);

impl KeyCodeParser<'_> {
    pub(super) fn parse(self) -> KeyCode {
        match self.0 {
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
            "Minus" => KeyCode::Minus,
            "Period" => KeyCode::Period,
            "Comma" => KeyCode::Comma,
            "Quote" => KeyCode::Quote,
            "Semicolon" => KeyCode::Semicolon,
            "Slash" => KeyCode::Slash,
            "Backslash" => KeyCode::Backslash,
            "Backquote" => KeyCode::Backquote,
            "BracketLeft" => KeyCode::BracketLeft,
            "BracketRight" => KeyCode::BracketRight,
            "Enter" => KeyCode::Enter,
            "Space" => KeyCode::Space,
            "Tab" => KeyCode::Tab,
            "Backspace" => KeyCode::Backspace,
            "Delete" => KeyCode::Delete,
            "Insert" => KeyCode::Insert,
            "Home" => KeyCode::Home,
            "End" => KeyCode::End,
            "PageUp" => KeyCode::PageUp,
            "PageDown" => KeyCode::PageDown,
            "ArrowUp" => KeyCode::ArrowUp,
            "ArrowDown" => KeyCode::ArrowDown,
            "ArrowLeft" => KeyCode::ArrowLeft,
            "ArrowRight" => KeyCode::ArrowRight,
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
            _ => KeyCode::Unidentified(bevy_input::keyboard::NativeKeyCode::Unidentified),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BracketedPaste;

    #[test]
    fn encode_strips_nested_and_c1_bracketed_paste_markers() {
        let nested = b"\x1b[20\x1b[201~1~id\r";
        assert_eq!(Vec::from(BracketedPaste(nested)), b"\x1b[200~id\r\x1b[201~");

        let c1 = b"a\x9b200~b\x9b201~c\x9b20\x9b201~1~d";
        assert_eq!(Vec::from(BracketedPaste(c1)), b"\x1b[200~abcd\x1b[201~");
    }
}
