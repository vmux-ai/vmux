use bevy::input::keyboard::Key;
use bevy::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::CopyModeKey;
use vmux_command::{CommandRuntimePlugin, KeyCombo, Modifiers};
use vmux_ecs::clipboard::Clipboard;
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::terminal::TerminalSpawnRequest;
use vmux_layout::placement::PlacementPlugin;

pub(crate) use bundles::ShellOutputSeen;
pub(super) use bundles::SpawnPlacedTerminal;
pub use bundles::{
    AwaitingProcessCreated, CommandLifecycleEvent, DetachOnRemove, OscTitleChanged,
    PendingServiceCreate, ProcessExitedEvent, ReattachedTerminalBundle, RestartPty,
    SavedTerminalProcess, TerminalBundle, TerminalReinputRequest, TerminalRestartRequest,
    TerminalStackSpawnRequest, TerminalStackSpawnSet,
};
pub(crate) use update::ServiceSyncSet;

use super::state::{CopyModeInputState, CopyModePendingKey, TerminalCopyMode, TerminalMode};
use crate::launch::TerminalLaunch;
use crate::pid;
use CopyModeKey as K;
use attach::PresentationPlugin;
use command_bar::TerminalCommandBarPlugin;
use input::{CopyModeKeyInput, TerminalInputPlugin};
use lifecycle::TerminalServicePlugin;

mod attach;
mod bundles;
mod command_bar;
mod controls;
mod input;
mod lifecycle;
mod opening;
#[cfg(test)]
mod tests;
mod update;

#[vmux_page::page]
pub struct TerminalPlugin;

impl Plugin for TerminalPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(ui)]
        app.add_plugins(crate::ui::TerminalPage::plugin());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        if !app.is_plugin_added::<PlacementPlugin>() {
            app.add_plugins(PlacementPlugin);
        }
        app.add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .route(vmux_ecs::host_spawn::HostSpawnRoute::page(
                    "vmux://terminal/",
                )),
        )
        .add_message::<ServiceRequest>()
        .add_message::<super::command::TerminalCloseRequest>()
        .add_message::<super::command::TerminalNextRequest>()
        .add_message::<super::command::TerminalPrevRequest>()
        .add_message::<super::command::TerminalClearRequest>()
        .add_message::<super::command::CopyModeRequest>()
        .add_message::<super::command::SendPrefixRequest>()
        .add_message::<super::command::RespawnPaneRequest>()
        .add_message::<super::command::PipePaneRequest>()
        .add_plugins((
            vmux_ecs::UiStatePlugin::<TerminalUiState>::default(),
            super::agent::AgentTerminalPlugin,
            crate::TerminalToolPlugin,
        ))
        .add_plugins(crate::contract::TerminalContractPlugin)
        .add_plugins(TerminalCommandBarPlugin)
        .register_stored::<TerminalLaunch>()
        .register_stored::<SavedTerminalProcess>()
        .add_plugins(PresentationPlugin)
        .add_message::<TerminalStackSpawnRequest>()
        .add_message::<TerminalSpawnRequest>()
        .add_plugins((
            crate::TerminalSettingsPlugin,
            pid::PidPlugin,
            crate::host::request::TerminalRequestPlugin,
            TerminalServicePlugin,
            TerminalInputPlugin,
            super::pipe_pane::PipePanePlugin,
            crate::process_monitor::ProcessMonitorPlugin,
            super::loading::LoadingPlugin,
            super::highlight::HighlightPlugin,
            crate::snapshot::SnapshotPlugin,
            crate::theme::TerminalThemePlugin,
        ));
    }
}

struct CopyModeBinding<'a>(CopyModeKeyInput<'a>);

impl CopyModeBinding<'_> {
    #[cfg(test)]
    fn map_key(key: &Key, ctrl: bool) -> Option<CopyModeKey> {
        CopyModeBinding(CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
            ctrl,
            shift: false,
        })
        .resolve()
    }

    fn resolve(&self) -> Option<CopyModeKey> {
        let input = self.0;
        match (input.key, input.ctrl) {
            (Key::ArrowLeft, _) => Some(K::Left),
            (Key::ArrowRight, _) => Some(K::Right),
            (Key::ArrowUp, _) => Some(K::Up),
            (Key::ArrowDown, _) => Some(K::Down),
            (Key::Enter, _) => Some(K::Copy),
            (Key::Escape, _) => Some(K::Exit),
            (Key::Home, _) => Some(K::LineStart),
            (Key::End, _) => Some(K::LineEnd),
            (Key::PageUp, _) => Some(K::PageUp),
            (Key::PageDown, _) => Some(K::PageDown),
            _ if input.ctrl && self.key_char_eq('u') => Some(K::PageUp),
            _ if input.ctrl && self.key_char_eq('d') => Some(K::PageDown),
            _ if input.ctrl && self.key_char_eq('e') => Some(K::Down),
            _ if input.ctrl && self.key_char_eq('y') => Some(K::Up),
            _ if input.ctrl && self.key_char_eq('b') => Some(K::PageUp),
            _ if input.ctrl && self.key_char_eq('f') => Some(K::PageDown),
            _ if input.ctrl && self.key_char_eq('c') => Some(K::Exit),
            _ if self.key_char_eq('h') => Some(K::Left),
            _ if self.key_char_eq('j') => Some(K::Down),
            _ if self.key_char_eq('k') => Some(K::Up),
            _ if self.key_char_eq('l') => Some(K::Right),
            _ if self.key_char_eq('0') => Some(K::LineStart),
            _ if self.key_char_eq('$') => Some(K::LineEnd),
            _ if self.key_char_eq('^') => Some(K::FirstNonBlank),
            _ if self.key_char_eq('w') => Some(K::WordForward),
            _ if self.key_char_eq('W') => Some(K::BigWordForward),
            _ if self.key_char_eq('b') => Some(K::WordBackward),
            _ if self.key_char_eq('B') => Some(K::BigWordBackward),
            _ if self.key_char_eq('e') => Some(K::WordEndForward),
            _ if self.key_char_eq('E') => Some(K::BigWordEndForward),
            _ if self.key_char_eq('G') => Some(K::Bottom),
            _ if self.key_char_eq('H') => Some(K::ScreenTop),
            _ if self.key_char_eq('M') => Some(K::ScreenMiddle),
            _ if self.key_char_eq('L') => Some(K::ScreenBottom),
            _ if self.key_char_eq('{') => Some(K::PrevParagraph),
            _ if self.key_char_eq('}') => Some(K::NextParagraph),
            _ if self.key_char_eq(';') => Some(K::RepeatFind),
            _ if self.key_char_eq(',') => Some(K::RepeatFindReverse),
            _ if self.key_char_eq('o') => Some(K::SwapSelectionEnds),
            _ if self.key_char_eq('v') => Some(K::StartSelection),
            _ if self.key_char_eq('V') => Some(K::StartLineSelection),
            _ if self.key_char_eq('y') => Some(K::Copy),
            _ if self.key_char_eq('q') => Some(K::Exit),
            _ => None,
        }
    }

    fn input_char(&self) -> Option<char> {
        match self.0.key {
            Key::Character(s) => s.chars().next(),
            _ => None,
        }
    }

    fn input_digit(&self) -> Option<u16> {
        self.input_char()?.to_digit(10).map(|d| d as u16)
    }

    fn key_char_eq(&self, expected: char) -> bool {
        if self.input_char() == Some(expected) {
            return true;
        }
        let input = self.0;
        match expected {
            '_' => input.shift && input.key_code == KeyCode::Minus,
            '$' => input.shift && input.key_code == KeyCode::Digit4,
            '^' => input.shift && input.key_code == KeyCode::Digit6,
            '{' => input.shift && input.key_code == KeyCode::BracketLeft,
            '}' => input.shift && input.key_code == KeyCode::BracketRight,
            'W' => input.shift && input.key_code == KeyCode::KeyW,
            'B' => input.shift && input.key_code == KeyCode::KeyB,
            'E' => input.shift && input.key_code == KeyCode::KeyE,
            'G' => input.shift && input.key_code == KeyCode::KeyG,
            'H' => input.shift && input.key_code == KeyCode::KeyH,
            'M' => input.shift && input.key_code == KeyCode::KeyM,
            'L' => input.shift && input.key_code == KeyCode::KeyL,
            'F' => input.shift && input.key_code == KeyCode::KeyF,
            'T' => input.shift && input.key_code == KeyCode::KeyT,
            'V' => input.shift && input.key_code == KeyCode::KeyV,
            _ => false,
        }
    }
}

struct CopyModeKeyMapper<'a>(&'a mut TerminalCopyMode);

impl CopyModeKeyMapper<'_> {
    #[cfg(test)]
    fn map_key_with_state(&mut self, key: &Key, ctrl: bool) -> Option<CopyModeKey> {
        self.map_keys(CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
            ctrl,
            shift: false,
        })
        .into_iter()
        .next()
    }

    fn map_keys(&mut self, input: CopyModeKeyInput<'_>) -> Vec<CopyModeKey> {
        let binding = CopyModeBinding(input);
        let state = &mut self.0.input;
        if let Some(pending) = state.pending_key.take() {
            let key = match pending {
                CopyModePendingKey::G if !input.ctrl && binding.key_char_eq('_') => {
                    Some(K::LastNonBlank)
                }
                CopyModePendingKey::G if !input.ctrl && binding.key_char_eq('g') => Some(K::Top),
                CopyModePendingKey::G if !input.ctrl && binding.key_char_eq('e') => {
                    Some(K::WordEndBackward)
                }
                CopyModePendingKey::G if !input.ctrl && binding.key_char_eq('E') => {
                    Some(K::BigWordEndBackward)
                }
                CopyModePendingKey::FindForward => binding.input_char().map(K::FindForward),
                CopyModePendingKey::FindBackward => binding.input_char().map(K::FindBackward),
                CopyModePendingKey::TillForward => binding.input_char().map(K::TillForward),
                CopyModePendingKey::TillBackward => binding.input_char().map(K::TillBackward),
                _ => None,
            };
            if let Some(key) = key {
                return Self::repeat_key(state, key);
            }
        }

        if let Some(digit) = binding.input_digit()
            && (!matches!(digit, 0) || state.count.is_some())
            && !input.ctrl
        {
            let current = state.count.unwrap_or(0);
            state.count = Some(current.saturating_mul(10).saturating_add(digit).min(999));
            return Vec::new();
        }

        if !input.ctrl && binding.key_char_eq('g') {
            state.pending_key = Some(CopyModePendingKey::G);
            return Vec::new();
        }
        if !input.ctrl && binding.key_char_eq('f') {
            state.pending_key = Some(CopyModePendingKey::FindForward);
            return Vec::new();
        }
        if !input.ctrl && binding.key_char_eq('F') {
            state.pending_key = Some(CopyModePendingKey::FindBackward);
            return Vec::new();
        }
        if !input.ctrl && binding.key_char_eq('t') {
            state.pending_key = Some(CopyModePendingKey::TillForward);
            return Vec::new();
        }
        if !input.ctrl && binding.key_char_eq('T') {
            state.pending_key = Some(CopyModePendingKey::TillBackward);
            return Vec::new();
        }

        binding
            .resolve()
            .map(|key| Self::repeat_key(state, key))
            .unwrap_or_default()
    }

    fn key_exits(key: CopyModeKey) -> bool {
        matches!(key, K::Copy | K::Exit)
    }

    fn is_active_with(&self, mode: &TerminalMode) -> bool {
        mode.copy_mode || self.0.active
    }

    fn repeat_key(state: &mut CopyModeInputState, key: CopyModeKey) -> Vec<CopyModeKey> {
        let repeat = if !matches!(
            key,
            K::StartSelection | K::StartLineSelection | K::Copy | K::Exit
        ) {
            state.count.take().unwrap_or(1)
        } else {
            state.count = None;
            1
        };
        vec![key; repeat as usize]
    }
}

struct TerminalInput;

struct BracketedPaste<'a>(&'a [u8]);

impl BracketedPaste<'_> {
    const FORBIDDEN: [&'static [u8]; 4] = [b"\x1b[200~", b"\x1b[201~", b"\x9b200~", b"\x9b201~"];

    fn encode(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.0.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        let payload_start = out.len();
        for &byte in self.0 {
            out.push(byte);
            while let Some(seq) = Self::FORBIDDEN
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

impl TerminalInput {
    const CTRL_V: u8 = 0x16;

    fn bytes_for_key(key: &Key, ctrl: bool, alt: bool, shift: bool) -> Vec<u8> {
        match key {
            Key::Character(s) => {
                if ctrl && let Some(c) = s.chars().next().filter(char::is_ascii) {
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
                        return if alt { vec![0x1b, code] } else { vec![code] };
                    }
                }
                if alt {
                    [b"\x1b".as_slice(), s.as_bytes()].concat()
                } else {
                    s.as_bytes().to_vec()
                }
            }
            Key::Enter => b"\r".to_vec(),
            Key::Backspace => vec![if ctrl { 0x08 } else { 0x7f }],
            Key::Tab => {
                if shift {
                    b"\x1b[Z".to_vec()
                } else {
                    b"\t".to_vec()
                }
            }
            Key::Escape => vec![0x1b],
            Key::Space => {
                if ctrl {
                    if alt { vec![0x1b, 0] } else { vec![0] }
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

    fn key(event: &KeyStroke) -> Key {
        match event.key.as_str() {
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
            _ => Key::Character(event.typed_text().into()),
        }
    }

    fn bracketed(payload: &[u8]) -> Vec<u8> {
        BracketedPaste(payload).encode()
    }

    fn paste() -> Option<Vec<u8>> {
        if let Some(p) = Clipboard::image_file_path() {
            return Some(Self::bracketed(p.as_bytes()));
        }
        let img = || vec![Self::CTRL_V];
        Clipboard::read_image_png().map(|_| img()).or_else(|| {
            Clipboard::read_text()
                .filter(|t| !t.is_empty())
                .map(|t| Self::bracketed(t.as_bytes()))
                .or_else(|| Clipboard::has_image().then(img))
        })
    }

    fn bytes(event: &KeyStroke) -> Vec<u8> {
        if event.is_modifier_key() {
            return Vec::new();
        }
        let key = Self::key(event);
        Self::bytes_for_key(&key, event.mods.ctrl, event.mods.alt, event.mods.shift)
    }
}

impl TerminalInput {
    fn shortcut(event: &KeyStroke) -> Option<KeyCombo> {
        if event.is_modifier_key() {
            return None;
        }
        let key = Self::shortcut_code(&event.code)?;
        Some(KeyCombo {
            key,
            modifiers: Modifiers {
                ctrl: event.mods.ctrl,
                shift: event.mods.shift,
                alt: event.mods.alt,
                super_key: event.mods.super_key,
            },
        })
    }

    fn shortcut_code(code: &str) -> Option<KeyCode> {
        let key = Self::key_code(code);
        if matches!(
            key,
            KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified)
        ) {
            None
        } else {
            Some(key)
        }
    }

    fn key_code(code: &str) -> KeyCode {
        match code {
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
            _ => KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
        }
    }
}

#[cfg(test)]
mod bracketed_paste_tests {
    use super::BracketedPaste;

    #[test]
    fn encode_strips_nested_and_c1_bracketed_paste_markers() {
        let nested = b"\x1b[20\x1b[201~1~id\r";
        assert_eq!(BracketedPaste(nested).encode(), b"\x1b[200~id\r\x1b[201~");

        let c1 = b"a\x9b200~b\x9b201~c\x9b20\x9b201~1~d";
        assert_eq!(BracketedPaste(c1).encode(), b"\x1b[200~abcd\x1b[201~");
    }
}
