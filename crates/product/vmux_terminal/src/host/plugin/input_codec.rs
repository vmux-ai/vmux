use bevy_input::keyboard::{Key, NativeKeyCode};
use bevy_input::prelude::KeyCode;
use vmux_api::input::{KeyStroke, KeyStrokeKind};
use vmux_ecs::clipboard::Clipboard;
use vmux_manifest::command::{KeyCombo, Modifiers};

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
    const FORBIDDEN: [&'static [u8]; 4] = [b"\x1b[200~", b"\x1b[201~", b"\x9b200~", b"\x9b201~"];
}

pub(super) struct ClipboardPaste(pub(super) Option<Vec<u8>>);

impl ClipboardPaste {
    const CTRL_V: u8 = 0x16;
}

impl From<()> for ClipboardPaste {
    fn from((): ()) -> Self {
        if let Some(p) = Clipboard::image_file_path() {
            return Self(Some(Vec::from(BracketedPaste(p.as_bytes()))));
        }
        let img = || vec![Self::CTRL_V];
        Self(Clipboard::read_image_png().map(|_| img()).or_else(|| {
            Clipboard::read_text()
                .filter(|t| !t.is_empty())
                .map(|t| Vec::from(BracketedPaste(t.as_bytes())))
                .or_else(|| Clipboard::has_image().then(img))
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct KeyStrokeCodec<'a>(pub(super) &'a KeyStroke);

impl From<KeyStrokeCodec<'_>> for Key {
    fn from(codec: KeyStrokeCodec<'_>) -> Self {
        match codec.0.key.as_str() {
            "Enter" => Self::Enter,
            "Backspace" => Self::Backspace,
            "Tab" => Self::Tab,
            "Escape" | "Esc" => Self::Escape,
            " " | "Space" => Self::Space,
            "ArrowUp" => Self::ArrowUp,
            "ArrowDown" => Self::ArrowDown,
            "ArrowRight" => Self::ArrowRight,
            "ArrowLeft" => Self::ArrowLeft,
            "Home" => Self::Home,
            "End" => Self::End,
            "PageUp" => Self::PageUp,
            "PageDown" => Self::PageDown,
            "Delete" => Self::Delete,
            "Insert" => Self::Insert,
            _ => Self::Character(codec.0.as_ref().into()),
        }
    }
}

impl From<KeyStrokeCodec<'_>> for Option<KeyCombo> {
    fn from(codec: KeyStrokeCodec<'_>) -> Self {
        if KeyStrokeKind::from(codec.0) == KeyStrokeKind::Modifier {
            return None;
        }
        let key = KeyCode::from(KeyCodeParser(&codec.0.code));
        if matches!(key, KeyCode::Unidentified(NativeKeyCode::Unidentified)) {
            return None;
        }
        Some(KeyCombo {
            key,
            modifiers: Modifiers {
                ctrl: codec.0.mods.ctrl,
                shift: codec.0.mods.shift,
                alt: codec.0.mods.alt,
                super_key: codec.0.mods.super_key,
            },
        })
    }
}

impl From<KeyStrokeCodec<'_>> for Vec<u8> {
    fn from(codec: KeyStrokeCodec<'_>) -> Self {
        if KeyStrokeKind::from(codec.0) == KeyStrokeKind::Modifier {
            return Self::new();
        }
        let key = Key::from(codec);
        Self::from(KeyByteInput {
            key: &key,
            ctrl: codec.0.mods.ctrl,
            alt: codec.0.mods.alt,
            shift: codec.0.mods.shift,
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

impl From<KeyCodeParser<'_>> for KeyCode {
    fn from(parser: KeyCodeParser<'_>) -> Self {
        match parser.0 {
            "KeyA" => Self::KeyA,
            "KeyB" => Self::KeyB,
            "KeyC" => Self::KeyC,
            "KeyD" => Self::KeyD,
            "KeyE" => Self::KeyE,
            "KeyF" => Self::KeyF,
            "KeyG" => Self::KeyG,
            "KeyH" => Self::KeyH,
            "KeyI" => Self::KeyI,
            "KeyJ" => Self::KeyJ,
            "KeyK" => Self::KeyK,
            "KeyL" => Self::KeyL,
            "KeyM" => Self::KeyM,
            "KeyN" => Self::KeyN,
            "KeyO" => Self::KeyO,
            "KeyP" => Self::KeyP,
            "KeyQ" => Self::KeyQ,
            "KeyR" => Self::KeyR,
            "KeyS" => Self::KeyS,
            "KeyT" => Self::KeyT,
            "KeyU" => Self::KeyU,
            "KeyV" => Self::KeyV,
            "KeyW" => Self::KeyW,
            "KeyX" => Self::KeyX,
            "KeyY" => Self::KeyY,
            "KeyZ" => Self::KeyZ,
            "Digit0" => Self::Digit0,
            "Digit1" => Self::Digit1,
            "Digit2" => Self::Digit2,
            "Digit3" => Self::Digit3,
            "Digit4" => Self::Digit4,
            "Digit5" => Self::Digit5,
            "Digit6" => Self::Digit6,
            "Digit7" => Self::Digit7,
            "Digit8" => Self::Digit8,
            "Digit9" => Self::Digit9,
            "Equal" => Self::Equal,
            "Minus" => Self::Minus,
            "Period" => Self::Period,
            "Comma" => Self::Comma,
            "Quote" => Self::Quote,
            "Semicolon" => Self::Semicolon,
            "Slash" => Self::Slash,
            "Backslash" => Self::Backslash,
            "Backquote" => Self::Backquote,
            "BracketLeft" => Self::BracketLeft,
            "BracketRight" => Self::BracketRight,
            "Enter" => Self::Enter,
            "Space" => Self::Space,
            "Tab" => Self::Tab,
            "Backspace" => Self::Backspace,
            "Delete" => Self::Delete,
            "Insert" => Self::Insert,
            "Home" => Self::Home,
            "End" => Self::End,
            "PageUp" => Self::PageUp,
            "PageDown" => Self::PageDown,
            "ArrowUp" => Self::ArrowUp,
            "ArrowDown" => Self::ArrowDown,
            "ArrowLeft" => Self::ArrowLeft,
            "ArrowRight" => Self::ArrowRight,
            "Escape" => Self::Escape,
            "F1" => Self::F1,
            "F2" => Self::F2,
            "F3" => Self::F3,
            "F4" => Self::F4,
            "F5" => Self::F5,
            "F6" => Self::F6,
            "F7" => Self::F7,
            "F8" => Self::F8,
            "F9" => Self::F9,
            "F10" => Self::F10,
            "F11" => Self::F11,
            "F12" => Self::F12,
            _ => Self::Unidentified(NativeKeyCode::Unidentified),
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
