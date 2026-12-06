use bevy::input::keyboard::Key;
use bevy::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::CopyModeKey;
use vmux_clipboard::Clipboard;
use vmux_command::{CommandRuntimePlugin, KeyCombo, Modifiers};
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::terminal::TerminalSpawnRequest;
use vmux_layout::placement::PlacementPlugin;

pub(crate) use bundles::ShellOutputSeen;
pub(super) use bundles::SpawnPlacedTerminal;
pub use bundles::{
    AwaitingProcessCreated, CommandLifecycleEvent, OscTitleChanged, PendingServiceCreate,
    ProcessExitedEvent, ReattachedTerminalBundle, RestartPty, TerminalBundle,
    TerminalReinputRequest, TerminalRestartRequest, TerminalStackSpawnRequest,
    TerminalStackSpawnSet,
};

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
        app.add_plugins(Self::manifest().plugin().route(
            vmux_ecs::host_spawn::HostSpawnRoute::page("vmux://terminal/"),
        ))
        .add_message::<ServiceRequest>()
        .add_message::<super::command::TerminalCloseRequest>()
        .add_message::<super::command::TerminalNextRequest>()
        .add_message::<super::command::TerminalPrevRequest>()
        .add_message::<super::command::TerminalClearRequest>()
        .add_message::<super::command::CopyModeRequest>()
        .add_plugins((
            vmux_ecs::UiStatePlugin::<TerminalUiState>::default(),
            super::agent::AgentTerminalPlugin,
            crate::TerminalToolPlugin,
        ))
        .add_plugins(crate::contract::TerminalContractPlugin)
        .add_plugins(TerminalCommandBarPlugin)
        .register_stored::<TerminalLaunch>()
        .add_plugins(PresentationPlugin)
        .add_message::<TerminalStackSpawnRequest>()
        .add_message::<TerminalSpawnRequest>()
        .add_plugins((
            pid::PidPlugin,
            crate::host::request::TerminalRequestPlugin,
            TerminalServicePlugin,
            TerminalInputPlugin,
            crate::process_monitor::ProcessMonitorPlugin,
            super::loading::LoadingPlugin,
            crate::snapshot::SnapshotPlugin,
            crate::theme::TerminalThemePlugin,
        ));
    }
}

impl TerminalCopyMode {
    #[cfg(test)]
    fn map_key(key: &Key, ctrl: bool) -> Option<CopyModeKey> {
        Self::map_key_from_input(CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
            ctrl,
            shift: false,
        })
    }

    fn map_key_from_input(input: CopyModeKeyInput<'_>) -> Option<CopyModeKey> {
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
            _ if input.ctrl && Self::key_char_eq(input, 'u') => Some(K::PageUp),
            _ if input.ctrl && Self::key_char_eq(input, 'd') => Some(K::PageDown),
            _ if input.ctrl && Self::key_char_eq(input, 'e') => Some(K::Down),
            _ if input.ctrl && Self::key_char_eq(input, 'y') => Some(K::Up),
            _ if input.ctrl && Self::key_char_eq(input, 'b') => Some(K::PageUp),
            _ if input.ctrl && Self::key_char_eq(input, 'f') => Some(K::PageDown),
            _ if input.ctrl && Self::key_char_eq(input, 'c') => Some(K::Exit),
            _ if Self::key_char_eq(input, 'h') => Some(K::Left),
            _ if Self::key_char_eq(input, 'j') => Some(K::Down),
            _ if Self::key_char_eq(input, 'k') => Some(K::Up),
            _ if Self::key_char_eq(input, 'l') => Some(K::Right),
            _ if Self::key_char_eq(input, '0') => Some(K::LineStart),
            _ if Self::key_char_eq(input, '$') => Some(K::LineEnd),
            _ if Self::key_char_eq(input, '^') => Some(K::FirstNonBlank),
            _ if Self::key_char_eq(input, 'w') => Some(K::WordForward),
            _ if Self::key_char_eq(input, 'W') => Some(K::BigWordForward),
            _ if Self::key_char_eq(input, 'b') => Some(K::WordBackward),
            _ if Self::key_char_eq(input, 'B') => Some(K::BigWordBackward),
            _ if Self::key_char_eq(input, 'e') => Some(K::WordEndForward),
            _ if Self::key_char_eq(input, 'E') => Some(K::BigWordEndForward),
            _ if Self::key_char_eq(input, 'G') => Some(K::Bottom),
            _ if Self::key_char_eq(input, 'H') => Some(K::ScreenTop),
            _ if Self::key_char_eq(input, 'M') => Some(K::ScreenMiddle),
            _ if Self::key_char_eq(input, 'L') => Some(K::ScreenBottom),
            _ if Self::key_char_eq(input, '{') => Some(K::PrevParagraph),
            _ if Self::key_char_eq(input, '}') => Some(K::NextParagraph),
            _ if Self::key_char_eq(input, ';') => Some(K::RepeatFind),
            _ if Self::key_char_eq(input, ',') => Some(K::RepeatFindReverse),
            _ if Self::key_char_eq(input, 'o') => Some(K::SwapSelectionEnds),
            _ if Self::key_char_eq(input, 'v') => Some(K::StartSelection),
            _ if Self::key_char_eq(input, 'V') => Some(K::StartLineSelection),
            _ if Self::key_char_eq(input, 'y') => Some(K::Copy),
            _ if Self::key_char_eq(input, 'q') => Some(K::Exit),
            _ => None,
        }
    }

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
        let state = &mut self.input;
        if let Some(pending) = state.pending_key.take() {
            let key = match pending {
                CopyModePendingKey::G if !input.ctrl && Self::key_char_eq(input, '_') => {
                    Some(K::LastNonBlank)
                }
                CopyModePendingKey::G if !input.ctrl && Self::key_char_eq(input, 'g') => {
                    Some(K::Top)
                }
                CopyModePendingKey::G if !input.ctrl && Self::key_char_eq(input, 'e') => {
                    Some(K::WordEndBackward)
                }
                CopyModePendingKey::G if !input.ctrl && Self::key_char_eq(input, 'E') => {
                    Some(K::BigWordEndBackward)
                }
                CopyModePendingKey::FindForward => Self::input_char(input).map(K::FindForward),
                CopyModePendingKey::FindBackward => Self::input_char(input).map(K::FindBackward),
                CopyModePendingKey::TillForward => Self::input_char(input).map(K::TillForward),
                CopyModePendingKey::TillBackward => Self::input_char(input).map(K::TillBackward),
                _ => None,
            };
            if let Some(key) = key {
                return Self::repeat_key(state, key);
            }
        }

        if let Some(digit) = Self::input_digit(input)
            && (!matches!(digit, 0) || state.count.is_some())
            && !input.ctrl
        {
            let current = state.count.unwrap_or(0);
            state.count = Some(current.saturating_mul(10).saturating_add(digit).min(999));
            return Vec::new();
        }

        if !input.ctrl && Self::key_char_eq(input, 'g') {
            state.pending_key = Some(CopyModePendingKey::G);
            return Vec::new();
        }
        if !input.ctrl && Self::key_char_eq(input, 'f') {
            state.pending_key = Some(CopyModePendingKey::FindForward);
            return Vec::new();
        }
        if !input.ctrl && Self::key_char_eq(input, 'F') {
            state.pending_key = Some(CopyModePendingKey::FindBackward);
            return Vec::new();
        }
        if !input.ctrl && Self::key_char_eq(input, 't') {
            state.pending_key = Some(CopyModePendingKey::TillForward);
            return Vec::new();
        }
        if !input.ctrl && Self::key_char_eq(input, 'T') {
            state.pending_key = Some(CopyModePendingKey::TillBackward);
            return Vec::new();
        }

        Self::map_key_from_input(input)
            .map(|key| Self::repeat_key(state, key))
            .unwrap_or_default()
    }

    fn key_exits(key: CopyModeKey) -> bool {
        matches!(key, K::Copy | K::Exit)
    }

    fn is_active_with(&self, mode: &TerminalMode) -> bool {
        mode.copy_mode || self.active
    }

    fn repeat_key(state: &mut CopyModeInputState, key: CopyModeKey) -> Vec<CopyModeKey> {
        let repeat = if Self::key_uses_count(key) {
            state.count.take().unwrap_or(1)
        } else {
            state.count = None;
            1
        };
        vec![key; repeat as usize]
    }

    fn key_uses_count(key: CopyModeKey) -> bool {
        !matches!(
            key,
            K::StartSelection | K::StartLineSelection | K::Copy | K::Exit
        )
    }

    fn input_char(input: CopyModeKeyInput<'_>) -> Option<char> {
        match input.key {
            Key::Character(s) => s.chars().next(),
            _ => None,
        }
    }

    fn input_digit(input: CopyModeKeyInput<'_>) -> Option<u16> {
        let c = Self::input_char(input)?;
        c.to_digit(10).map(|d| d as u16)
    }

    fn key_char_eq(input: CopyModeKeyInput<'_>, expected: char) -> bool {
        if Self::input_char(input) == Some(expected) {
            return true;
        }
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

struct TerminalInput;

impl TerminalInput {
    const CTRL_V: u8 = 0x16;

    fn bytes_for_key(key: &Key, ctrl: bool, alt: bool) -> Vec<u8> {
        match key {
            Key::Character(s) => {
                if ctrl && let Some(c) = s.chars().next() {
                    let code = (c.to_ascii_lowercase() as u8)
                        .wrapping_sub(b'a')
                        .wrapping_add(1);
                    if code <= 26 {
                        let mut v = Vec::new();
                        if alt {
                            v.push(0x1b);
                        }
                        v.push(code);
                        return v;
                    }
                }
                if alt {
                    let mut v = vec![0x1b];
                    v.extend_from_slice(s.as_bytes());
                    return v;
                }
                s.as_bytes().to_vec()
            }
            Key::Enter => b"\r".to_vec(),
            Key::Backspace => {
                if ctrl {
                    vec![0x08]
                } else {
                    vec![0x7f]
                }
            }
            Key::Tab => b"\t".to_vec(),
            Key::Escape => vec![0x1b],
            Key::Space => {
                if ctrl {
                    let mut v = Vec::new();
                    if alt {
                        v.push(0x1b);
                    }
                    v.push(0);
                    return v;
                }
                b" ".to_vec()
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
        let mut data = Vec::with_capacity(payload.len() + 12);
        data.extend_from_slice(b"\x1b[200~");
        data.extend_from_slice(payload);
        data.extend_from_slice(b"\x1b[201~");
        data
    }

    fn paste() -> Option<Vec<u8>> {
        if let Some(path) = Clipboard::image_file_path() {
            return Some(Self::bracketed(path.as_bytes()));
        }
        if Clipboard::has_image() {
            return Some(vec![Self::CTRL_V]);
        }
        let text = Clipboard::read_text()?;
        (!text.is_empty()).then(|| Self::bracketed(text.as_bytes()))
    }

    fn bytes(event: &KeyStroke) -> Vec<u8> {
        if event.is_modifier_key() {
            return Vec::new();
        }
        let key = Self::key(event);
        Self::bytes_for_key(&key, event.mods.ctrl, event.mods.alt)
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
