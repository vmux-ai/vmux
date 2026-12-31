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
use vmux_ecs::host_spawn::{HostSpawnRoute, HostSpawnRouteKind};
use vmux_ecs::page::PageManifestPlugin;
use vmux_manifest::command::CommandMessagePlugin;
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
            PageManifestPlugin::new(Self::manifest()).route(HostSpawnRoute {
                kind: HostSpawnRouteKind::Page,
                target: "vmux://terminal/",
            }),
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

enum CopyModeBinding<'a> {
    Key(CopyModeKeyInput<'a>),
    Pending(CopyModePendingKey, CopyModeKeyInput<'a>),
    Prompt(&'a mut CopyModePrompt, CopyModeKeyInput<'a>),
    State(&'a mut CopyModeInputState, CopyModeKeyInput<'a>),
}

#[cfg(test)]
impl CopyModeBinding<'_> {
    fn map_key(key: &Key, ctrl: bool) -> Option<CopyModeKey> {
        Option::from(&CopyModeBinding::Key(CopyModeKeyInput {
            key,
            key_code: KeyCode::Unidentified(NativeKeyCode::Unidentified),
            ctrl,
            shift: false,
        }))
    }
}

impl From<CopyModeBinding<'_>> for (bool, Option<CopyModeKey>) {
    fn from(binding: CopyModeBinding<'_>) -> Self {
        let CopyModeBinding::Prompt(prompt, input) = binding else {
            return (false, None);
        };
        let key_binding = CopyModeBinding::Key(input);
        match input.key {
            Key::Escape => (true, None),
            Key::Backspace => {
                prompt.input.pop();
                (false, None)
            }
            Key::Enter => {
                let text = mem::take(&mut prompt.input);
                let key = match prompt.kind {
                    CopyModePromptKind::SearchForward => Some(K::SearchForward(text)),
                    CopyModePromptKind::SearchBackward => Some(K::SearchBackward(text)),
                    CopyModePromptKind::GotoLine => {
                        text.trim().parse::<u32>().ok().map(K::GotoLine)
                    }
                };
                (true, key)
            }
            _ if input.ctrl && key_binding == 'c' => (true, None),
            _ => {
                if !input.ctrl
                    && let Some(ch) = Option::<char>::from(&key_binding)
                    && !ch.is_control()
                {
                    prompt.input.push(ch);
                }
                (false, None)
            }
        }
    }
}

impl From<&CopyModeBinding<'_>> for Option<CopyModeKey> {
    fn from(binding: &CopyModeBinding<'_>) -> Self {
        match *binding {
            CopyModeBinding::Pending(pending, input) => {
                let key_binding = CopyModeBinding::Key(input);
                match pending {
                    CopyModePendingKey::G if !input.ctrl && key_binding == '_' => {
                        Some(K::LastNonBlank)
                    }
                    CopyModePendingKey::G if !input.ctrl && key_binding == 'g' => Some(K::Top),
                    CopyModePendingKey::G if !input.ctrl && key_binding == 'e' => {
                        Some(K::WordEndBackward)
                    }
                    CopyModePendingKey::G if !input.ctrl && key_binding == 'E' => {
                        Some(K::BigWordEndBackward)
                    }
                    CopyModePendingKey::FindForward => {
                        Option::<char>::from(&key_binding).map(K::FindForward)
                    }
                    CopyModePendingKey::FindBackward => {
                        Option::<char>::from(&key_binding).map(K::FindBackward)
                    }
                    CopyModePendingKey::TillForward => {
                        Option::<char>::from(&key_binding).map(K::TillForward)
                    }
                    CopyModePendingKey::TillBackward => {
                        Option::<char>::from(&key_binding).map(K::TillBackward)
                    }
                    _ => None,
                }
            }
            CopyModeBinding::Key(input) => {
                let eq = |ch: char| *binding == ch;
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
                    _ if input.ctrl && eq('u') => Some(K::PageUp),
                    _ if input.ctrl && eq('d') => Some(K::PageDown),
                    _ if input.ctrl && eq('e') => Some(K::Down),
                    _ if input.ctrl && eq('y') => Some(K::Up),
                    _ if input.ctrl && eq('b') => Some(K::PageUp),
                    _ if input.ctrl && eq('f') => Some(K::PageDown),
                    _ if input.ctrl && eq('v') => Some(K::ToggleBlockSelection),
                    _ if input.ctrl && eq('c') => Some(K::Exit),
                    _ if eq('h') => Some(K::Left),
                    _ if eq('j') => Some(K::Down),
                    _ if eq('k') => Some(K::Up),
                    _ if eq('l') => Some(K::Right),
                    _ if eq('0') => Some(K::LineStart),
                    _ if eq('$') => Some(K::LineEnd),
                    _ if eq('^') => Some(K::FirstNonBlank),
                    _ if eq('w') => Some(K::WordForward),
                    _ if eq('W') => Some(K::BigWordForward),
                    _ if eq('b') => Some(K::WordBackward),
                    _ if eq('B') => Some(K::BigWordBackward),
                    _ if eq('e') => Some(K::WordEndForward),
                    _ if eq('E') => Some(K::BigWordEndForward),
                    _ if eq('G') => Some(K::Bottom),
                    _ if eq('H') => Some(K::ScreenTop),
                    _ if eq('M') => Some(K::ScreenMiddle),
                    _ if eq('L') => Some(K::ScreenBottom),
                    _ if eq('{') => Some(K::PrevParagraph),
                    _ if eq('}') => Some(K::NextParagraph),
                    _ if eq(';') => Some(K::RepeatFind),
                    _ if eq(',') => Some(K::RepeatFindReverse),
                    _ if eq('n') => Some(K::SearchNext),
                    _ if eq('N') => Some(K::SearchPrev),
                    _ if eq('o') => Some(K::SwapSelectionEnds),
                    _ if eq('v') => Some(K::StartSelection),
                    _ if eq('V') => Some(K::StartLineSelection),
                    _ if eq('y') => Some(K::Copy),
                    _ if eq('q') => Some(K::Exit),
                    _ => None,
                }
            }
            CopyModeBinding::Prompt(..) | CopyModeBinding::State(..) => None,
        }
    }
}

impl From<&CopyModeBinding<'_>> for Option<char> {
    fn from(binding: &CopyModeBinding<'_>) -> Self {
        let input = match binding {
            CopyModeBinding::Key(input)
            | CopyModeBinding::Pending(_, input)
            | CopyModeBinding::Prompt(_, input)
            | CopyModeBinding::State(_, input) => input,
        };
        match input.key {
            Key::Character(s) => s.chars().next(),
            _ => None,
        }
    }
}

impl PartialEq<char> for CopyModeBinding<'_> {
    fn eq(&self, expected: &char) -> bool {
        if Option::<char>::from(self) == Some(*expected) {
            return true;
        }
        let input = match self {
            CopyModeBinding::Key(input)
            | CopyModeBinding::Pending(_, input)
            | CopyModeBinding::Prompt(_, input)
            | CopyModeBinding::State(_, input) => input,
        };
        match *expected {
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

impl From<CopyModeBinding<'_>> for Vec<CopyModeKey> {
    fn from(binding: CopyModeBinding<'_>) -> Self {
        let CopyModeBinding::State(state, input) = binding else {
            return Self::new();
        };
        if let Some(prompt) = state.prompt.as_mut() {
            let (close, key) =
                <(bool, Option<CopyModeKey>)>::from(CopyModeBinding::Prompt(prompt, input));
            if close {
                state.prompt = None;
            }
            return key.into_iter().collect();
        }
        let binding = CopyModeBinding::Key(input);
        let pending_resolved = state.pending_key.take().and_then(|pending| {
            Option::<CopyModeKey>::from(&CopyModeBinding::Pending(pending, input))
        });
        let resolved = if pending_resolved.is_some() {
            pending_resolved
        } else if let Some(digit) = Option::<char>::from(&binding)
            .and_then(|ch| ch.to_digit(10))
            .map(|d| d as u16)
            && (!matches!(digit, 0) || state.count.is_some())
            && !input.ctrl
        {
            let next = state
                .count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(digit);
            state.count = Some(next.min(999));
            return Self::new();
        } else if !input.ctrl {
            for (ch, pending) in [
                ('g', CopyModePendingKey::G),
                ('f', CopyModePendingKey::FindForward),
                ('F', CopyModePendingKey::FindBackward),
                ('t', CopyModePendingKey::TillForward),
                ('T', CopyModePendingKey::TillBackward),
            ] {
                if binding == ch {
                    state.pending_key = Some(pending);
                    return Self::new();
                }
            }
            for (ch, kind) in [
                ('/', CopyModePromptKind::SearchForward),
                ('?', CopyModePromptKind::SearchBackward),
                (':', CopyModePromptKind::GotoLine),
            ] {
                if binding == ch {
                    state.prompt = Some(CopyModePrompt {
                        kind,
                        input: String::new(),
                    });
                    return Self::new();
                }
            }
            Option::<CopyModeKey>::from(&binding)
        } else {
            Option::<CopyModeKey>::from(&binding)
        };
        let Some(key) = resolved else {
            return Self::new();
        };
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
            state.count.take().unwrap_or(1)
        } else {
            state.count = None;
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
