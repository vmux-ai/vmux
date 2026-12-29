use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_input::keyboard::Key;
#[cfg(test)]
use bevy_input::keyboard::NativeKeyCode;
use bevy_input::prelude::*;
use bevy_window::{PrimaryWindow, Window};
use vmux_api::protocol::{ClientMessage, CopyModeKey, ProcessId};
use vmux_contract::ComputeFocusSet;
use vmux_contract::event::TerminalUiState;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::page::{PaneFontZoomRequest, PaneRestartRequest};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::terminal::TerminalSpawnRequest;
use vmux_ecs::host_spawn::HostSpawnRoute;
use vmux_ecs::page::PageManifestPlugin;
use vmux_feature::command::CommandMessagePlugin;
use vmux_transport::ServiceRequest;

pub(crate) use bundles::ShellOutputSeen;
pub(super) use bundles::SpawnPlacedTerminal;
pub use bundles::{
    AwaitingProcessCreated, CommandLifecycleEvent, DetachOnRemove, OscTitleChanged,
    PendingServiceCreate, ProcessExitedEvent, ReattachedTerminalBundle, RestartPty,
    SavedTerminalProcess, TerminalBundle, TerminalReinputRequest, TerminalRestartRequest,
    TerminalStackSpawnRequest, TerminalStackSpawnSet,
};
pub(crate) use input_codec::BracketedPaste;
pub(crate) use update::ServiceSyncSet;

use super::request::TerminalRequestPlugin;
use super::state::{
    CopyModeInputState, CopyModePendingKey, CopyModePrompt, CopyModePromptKind, TerminalMode,
};
use crate::launch::TerminalLaunch;
use crate::theme::TerminalFontSizeCommand;
use crate::{LiveTerminal, RunShellRequest, TerminalSendRequest, pid};
use CopyModeKey as K;
use attach::PresentationPlugin;
use command_bar::TerminalCommandBarPlugin;
use input::{CopyModeKeyInput, TerminalInputPlugin};
use lifecycle::TerminalServicePlugin;

pub(crate) mod attach;
mod bundles;
mod command_bar;
mod controls;
mod input;
mod input_codec;
mod lifecycle;
mod opening;
#[cfg(test)]
mod tests;
mod update;

#[vmux_page::page]
pub struct TerminalPlugin;

impl Plugin for TerminalPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::TerminalPage::plugin());
        app.add_plugins(
            PageManifestPlugin::new(Self::manifest())
                .route(HostSpawnRoute::page("vmux://terminal/")),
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
            CommandMessagePlugin {
                registrations: &[
                    super::command::TerminalCloseRequest::COMMAND_MESSAGE,
                    super::command::TerminalNextRequest::COMMAND_MESSAGE,
                    super::command::TerminalPrevRequest::COMMAND_MESSAGE,
                    super::command::TerminalClearRequest::COMMAND_MESSAGE,
                    super::command::CopyModeRequest::COMMAND_MESSAGE,
                    super::command::SendPrefixRequest::COMMAND_MESSAGE,
                    super::command::RespawnPaneRequest::COMMAND_MESSAGE,
                    super::command::PipePaneRequest::COMMAND_MESSAGE,
                ],
            },
        ))
        .add_message::<RunShellRequest>()
        .add_message::<TerminalFontSizeCommand>()
        .add_message::<PaneFontZoomRequest>()
        .add_message::<PaneRestartRequest>()
        .add_message::<TerminalReinputRequest>()
        .add_message::<TerminalSendRequest>()
        .add_plugins((
            TerminalCommandBarPlugin,
            WorkspaceStoredPlugin::<TerminalLaunch>::default(),
            WorkspaceStoredPlugin::<SavedTerminalProcess>::default(),
            PresentationPlugin,
        ))
        .add_message::<TerminalStackSpawnRequest>()
        .add_message::<TerminalSpawnRequest>()
        .add_plugins((
            crate::TerminalSettingsPlugin,
            pid::PidPlugin,
            TerminalRequestPlugin,
            TerminalServicePlugin,
            TerminalInputPlugin,
            super::pipe_pane::PipePanePlugin,
            super::paste_buffer::PasteBufferPlugin,
            super::monitor::TerminalMonitorPlugin,
            crate::process_monitor::ProcessMonitorPlugin,
            super::loading::LoadingPlugin,
            super::highlight::HighlightPlugin,
            crate::snapshot::SnapshotPlugin,
            crate::theme::TerminalThemePlugin,
            crate::grid::TerminalGridPlugin,
        ))
        .add_systems(Update, report_focus.after(ComputeFocusSet));
    }
}

struct CopyModeBinding<'a>(CopyModeKeyInput<'a>);

impl CopyModeBinding<'_> {
    #[cfg(test)]
    fn map_key(key: &Key, ctrl: bool) -> Option<CopyModeKey> {
        CopyModeBinding(CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(NativeKeyCode::Unidentified),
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
            _ if input.ctrl && self.key_char_eq('v') => Some(K::ToggleBlockSelection),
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
            _ if self.key_char_eq('n') => Some(K::SearchNext),
            _ if self.key_char_eq('N') => Some(K::SearchPrev),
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
            'N' => input.shift && input.key_code == KeyCode::KeyN,
            '?' => input.shift && input.key_code == KeyCode::Slash,
            ':' => input.shift && input.key_code == KeyCode::Semicolon,
            _ => false,
        }
    }
}

impl CopyModePrompt {
    fn apply(
        &mut self,
        binding: &CopyModeBinding<'_>,
        input: CopyModeKeyInput<'_>,
    ) -> (bool, Option<CopyModeKey>) {
        match input.key {
            Key::Escape => (true, None),
            Key::Backspace => {
                self.input.pop();
                (false, None)
            }
            Key::Enter => {
                let text = mem::take(&mut self.input);
                let key = match self.kind {
                    CopyModePromptKind::SearchForward => Some(K::SearchForward(text)),
                    CopyModePromptKind::SearchBackward => Some(K::SearchBackward(text)),
                    CopyModePromptKind::GotoLine => {
                        text.trim().parse::<u32>().ok().map(K::GotoLine)
                    }
                };
                (true, key)
            }
            _ if input.ctrl && binding.key_char_eq('c') => (true, None),
            _ => {
                if !input.ctrl
                    && let Some(ch) = binding.input_char()
                    && !ch.is_control()
                {
                    self.input.push(ch);
                }
                (false, None)
            }
        }
    }
}

impl CopyModePendingKey {
    fn resolve(self, binding: &CopyModeBinding<'_>, ctrl: bool) -> Option<CopyModeKey> {
        match self {
            Self::G if !ctrl && binding.key_char_eq('_') => Some(K::LastNonBlank),
            Self::G if !ctrl && binding.key_char_eq('g') => Some(K::Top),
            Self::G if !ctrl && binding.key_char_eq('e') => Some(K::WordEndBackward),
            Self::G if !ctrl && binding.key_char_eq('E') => Some(K::BigWordEndBackward),
            Self::FindForward => binding.input_char().map(K::FindForward),
            Self::FindBackward => binding.input_char().map(K::FindBackward),
            Self::TillForward => binding.input_char().map(K::TillForward),
            Self::TillBackward => binding.input_char().map(K::TillBackward),
            _ => None,
        }
    }
}

impl CopyModeInputState {
    fn map_keys(&mut self, input: CopyModeKeyInput<'_>) -> Vec<CopyModeKey> {
        let binding = CopyModeBinding(input);
        if let Some(prompt) = self.prompt.as_mut() {
            let (close, key) = prompt.apply(&binding, input);
            if close {
                self.prompt = None;
            }
            return key.into_iter().collect();
        }
        if let Some(pending) = self.pending_key.take()
            && let Some(key) = pending.resolve(&binding, input.ctrl)
        {
            return self.repeat_key(key);
        }
        if let Some(digit) = binding.input_digit()
            && (!matches!(digit, 0) || self.count.is_some())
            && !input.ctrl
        {
            let next = self
                .count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(digit);
            self.count = Some(next.min(999));
            return Vec::new();
        }
        if !input.ctrl && self.begin_prefix(&binding) {
            return Vec::new();
        }
        binding
            .resolve()
            .map(|key| self.repeat_key(key))
            .unwrap_or_default()
    }

    fn begin_prefix(&mut self, binding: &CopyModeBinding<'_>) -> bool {
        for (ch, pending) in [
            ('g', CopyModePendingKey::G),
            ('f', CopyModePendingKey::FindForward),
            ('F', CopyModePendingKey::FindBackward),
            ('t', CopyModePendingKey::TillForward),
            ('T', CopyModePendingKey::TillBackward),
        ] {
            if binding.key_char_eq(ch) {
                self.pending_key = Some(pending);
                return true;
            }
        }
        for (ch, kind) in [
            ('/', CopyModePromptKind::SearchForward),
            ('?', CopyModePromptKind::SearchBackward),
            (':', CopyModePromptKind::GotoLine),
        ] {
            if binding.key_char_eq(ch) {
                self.prompt = Some(CopyModePrompt {
                    kind,
                    input: String::new(),
                });
                return true;
            }
        }
        false
    }

    fn repeat_key(&mut self, key: CopyModeKey) -> Vec<CopyModeKey> {
        let repeatable = !matches!(
            key,
            K::StartSelection
                | K::StartLineSelection
                | K::ToggleBlockSelection
                | K::SearchForward(_)
                | K::SearchBackward(_)
                | K::GotoLine(_)
                | K::Copy
                | K::Exit
        );
        let repeat = if repeatable {
            self.count.take().unwrap_or(1)
        } else {
            self.count = None;
            1
        };
        vec![key; repeat as usize]
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FocusReportState(bool);

fn report_focus(
    focus: FocusedStack,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut terminals: Query<
        (
            Entity,
            &ProcessId,
            &ChildOf,
            &TerminalMode,
            Option<&mut FocusReportState>,
        ),
        LiveTerminal,
    >,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let window_focused = windows.iter().next().is_none_or(|window| window.focused);
    for (entity, process_id, parent, mode, state) in &mut terminals {
        let is_focused = window_focused && focus.stack == Some(parent.get());
        match state {
            Some(mut reported) => {
                if reported.0 != is_focused {
                    reported.0 = is_focused;
                    if mode.focus_reporting {
                        let seq: &[u8] = if is_focused { b"\x1b[I" } else { b"\x1b[O" };
                        service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                            process_id: *process_id,
                            data: seq.to_vec(),
                        }));
                    }
                }
            }
            None => {
                commands.entity(entity).insert(FocusReportState(is_focused));
            }
        }
    }
}
