use std::time::{Duration, Instant};

use bevy::{
    input::keyboard::Key,
    prelude::*,
    winit::{EventLoopProxyWrapper, WinitUserEvent},
};
use bevy_cef::prelude::UiInput;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_command::{CommandInvocation, Keymap};
use vmux_ecs::PageMetadata;
use vmux_ecs::service::ServiceRequest;

use super::{TerminalInput, TerminalPlugin};
use crate::Terminal;
use crate::host::link::LinkPlugin;
use crate::host::mouse::{MousePlugin, TerminalMouseState};
use crate::host::process_control::ProcessControlPlugin;
use crate::host::state::{TerminalCopyMode, TerminalMode, TerminalShortcutState};
use crate::pid::{Pid, PidIndexSet};

pub(super) struct TerminalInputPlugin;

impl Plugin for TerminalInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, initialize_state)
            .add_systems(Update, format_url.after(PidIndexSet))
            .add_plugins((MousePlugin, LinkPlugin, ProcessControlPlugin))
            .add_observer(term_key);
    }
}

#[derive(Clone, Copy)]
pub(super) struct CopyModeKeyInput<'a> {
    pub(super) key: &'a Key,
    pub(super) key_code: KeyCode,
    pub(super) ctrl: bool,
    pub(super) shift: bool,
}

#[cfg(test)]
impl<'a> CopyModeKeyInput<'a> {
    pub(super) fn new(key: &'a Key, key_code: KeyCode) -> Self {
        Self {
            key,
            key_code,
            ctrl: false,
            shift: false,
        }
    }

    pub(super) fn shift(key: &'a Key, key_code: KeyCode) -> Self {
        Self {
            shift: true,
            ..Self::new(key, key_code)
        }
    }
}

fn initialize_state(terminals: Query<Entity, Added<Terminal>>, mut commands: Commands) {
    for entity in &terminals {
        commands.entity(entity).insert((
            TerminalMode::default(),
            TerminalCopyMode::default(),
            TerminalShortcutState::default(),
            TerminalMouseState::default(),
        ));
    }
}

fn format_url(
    mut q: Query<
        (Option<&Pid>, &mut PageMetadata),
        (With<Terminal>, Or<(Changed<Pid>, Added<PageMetadata>)>),
    >,
) {
    for (pid, mut meta) in &mut q {
        let next = match pid {
            Some(pid) => pid.page_url(),
            None => TerminalPlugin::url().to_string(),
        };
        if meta.url != next {
            meta.url = next;
        }
    }
}

pub(super) fn resolve_terminal_input_targets(
    targeted_terminal_ids_by_stack: impl IntoIterator<Item = (Entity, ProcessId)>,
    any_keyboard_target_active: bool,
    focused_stack: Option<Entity>,
    terminal_ids_by_stack: impl IntoIterator<Item = (Entity, ProcessId)>,
) -> Vec<ProcessId> {
    let targeted: Vec<(Entity, ProcessId)> = targeted_terminal_ids_by_stack.into_iter().collect();
    let focused = focused_stack.and_then(|focused_stack| {
        let focused: Vec<ProcessId> = terminal_ids_by_stack
            .into_iter()
            .filter_map(|(stack, process_id)| (stack == focused_stack).then_some(process_id))
            .collect();
        (!focused.is_empty()).then_some(focused)
    });
    if !targeted.is_empty() {
        if let Some(focused_stack) = focused_stack {
            let focused: Vec<ProcessId> = targeted
                .iter()
                .filter_map(|(stack, process_id)| (*stack == focused_stack).then_some(*process_id))
                .collect();
            if !focused.is_empty() {
                return focused;
            }
        }
        if let Some(focused) = focused {
            return focused;
        }
        if focused_stack.is_some() {
            return Vec::new();
        }
        return targeted
            .into_iter()
            .map(|(_, process_id)| process_id)
            .collect();
    }
    if any_keyboard_target_active {
        return Vec::new();
    }
    focused.unwrap_or_default()
}

impl TerminalShortcutState {
    fn resolve(&mut self, event: &KeyStroke, map: &Keymap) -> (bool, Option<String>) {
        let Some(combo) = TerminalInput::shortcut(event) else {
            return (false, None);
        };
        let now = Instant::now();
        if let Some((_, started)) = self.pending_prefix.as_ref()
            && now.duration_since(*started) > Duration::from_millis(map.chord_timeout_ms)
        {
            self.pending_prefix = None;
        }

        if let Some((prefix, _)) = self.pending_prefix {
            if let Some(cmd) = map.chord(&prefix, &combo) {
                self.pending_prefix = None;
                return (true, Some(cmd));
            }
            self.pending_prefix = None;
        }

        if let Some(cmd) = map.direct(&combo)
            && (combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key)
        {
            return (true, Some(cmd));
        }

        if map.has_chord_prefix(&combo) {
            self.pending_prefix = Some((combo, now));
            return (true, None);
        }

        (false, None)
    }
}

fn term_key(
    trigger: On<UiInput<KeyStroke>>,
    mut terminals: Query<
        (
            &ProcessId,
            &TerminalMode,
            &mut TerminalCopyMode,
            &mut TerminalShortcutState,
        ),
        With<Terminal>,
    >,
    keymap: Single<&Keymap>,
    mut command_invocations: MessageWriter<CommandInvocation>,
    user_q: Query<Entity, With<vmux_ecs::team::User>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let event = &trigger.payload;
    let Ok((pid, mode, mut copy_mode, mut shortcuts)) = terminals.get_mut(entity) else {
        return;
    };
    let (consumed, command) = shortcuts.resolve(event, &keymap);
    if let Some(id) = command {
        let caller = user_q.single().unwrap_or(Entity::PLACEHOLDER);
        command_invocations.write(CommandInvocation::new(caller, id));
        if let Some(proxy) = proxy.as_ref() {
            let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
        }
        return;
    }
    if consumed {
        return;
    }
    if event.is_modifier_key() {
        return;
    }
    let process_id = *pid;
    let super_key = event.mods.super_key;
    if super_key {
        match event.code.as_str() {
            "KeyV" => {
                if let Some(data) = TerminalInput::paste() {
                    service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                        process_id,
                        data,
                    }));
                }
                return;
            }
            "KeyC" => {
                service_requests.write(ServiceRequest(ClientMessage::GetSelectionText {
                    process_id,
                }));
                return;
            }
            _ => return,
        }
    }

    if copy_mode.is_active_with(mode) {
        let key = TerminalInput::key(event);
        let mapped = copy_mode.map_keys(CopyModeKeyInput {
            key: &key,
            key_code: TerminalInput::key_code(&event.code),
            ctrl: event.mods.ctrl,
            shift: event.mods.shift,
        });
        for k in mapped {
            if TerminalCopyMode::key_exits(k) {
                copy_mode.set(false);
            }
            service_requests.write(ServiceRequest(ClientMessage::CopyModeKey {
                process_id,
                key: k,
            }));
        }
        return;
    }

    let data = TerminalInput::bytes(event);
    if !data.is_empty() {
        service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
            process_id,
            data,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::input::KeyModifiers;
    use vmux_command::CommandDefinition;

    use super::super::tests::process_id;

    #[test]
    fn terminal_input_targets_fallback_to_focused_terminal_in_user_mode() {
        let stack = Entity::from_bits(1);
        let process_id = process_id(7);

        let targets = resolve_terminal_input_targets([], false, Some(stack), [(stack, process_id)]);

        assert_eq!(targets, vec![process_id]);
    }

    #[test]
    fn terminal_input_targets_do_not_steal_input_from_non_terminal_target() {
        let stack = Entity::from_bits(1);

        let targets =
            resolve_terminal_input_targets([], true, Some(stack), [(stack, process_id(7))]);

        assert!(targets.is_empty());
    }

    #[test]
    fn terminal_input_targets_choose_focused_terminal_when_multiple_targets_exist() {
        let stale_stack = Entity::from_bits(1);
        let focused_stack = Entity::from_bits(2);
        let stale_pid = process_id(7);
        let focused_pid = process_id(8);

        let targets = resolve_terminal_input_targets(
            [(stale_stack, stale_pid), (focused_stack, focused_pid)],
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid), (focused_stack, focused_pid)],
        );

        assert_eq!(targets, vec![focused_pid]);
    }

    #[test]
    fn terminal_input_targets_choose_focused_terminal_when_targets_are_stale() {
        let stale_stack = Entity::from_bits(1);
        let focused_stack = Entity::from_bits(2);
        let stale_pid = process_id(7);
        let focused_pid = process_id(8);

        let targets = resolve_terminal_input_targets(
            [(stale_stack, stale_pid)],
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid), (focused_stack, focused_pid)],
        );

        assert_eq!(targets, vec![focused_pid]);
    }

    #[test]
    fn terminal_input_targets_ignore_stale_targets_when_focus_is_not_terminal() {
        let stale_stack = Entity::from_bits(1);
        let focused_stack = Entity::from_bits(2);
        let stale_pid = process_id(7);

        let targets = resolve_terminal_input_targets(
            [(stale_stack, stale_pid)],
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid)],
        );

        assert!(targets.is_empty());
    }

    #[test]
    fn web_terminal_shortcuts_emit_command_before_pty_input() {
        let event = KeyStroke {
            key: "l".to_string(),
            code: "KeyL".to_string(),
            mods: KeyModifiers {
                super_key: true,
                ..Default::default()
            },
            text: Some("l".to_string()),
            ..Default::default()
        };
        let mut state = TerminalShortcutState::default();
        let definitions =
            [
                CommandDefinition::new("command_bar_edit_page", "Edit Page", "Browser > Bar")
                    .direct("Super+l"),
            ];
        let keymap = Keymap::defaults_with(&definitions);

        assert_eq!(
            state.resolve(&event, &keymap),
            (true, Some("command_bar_edit_page".to_string()))
        );
    }

    #[test]
    fn web_terminal_menu_accel_shortcuts_emit_command_before_pty_input() {
        let event = KeyStroke {
            key: "S".to_string(),
            code: "KeyS".to_string(),
            mods: KeyModifiers {
                shift: true,
                super_key: true,
                ..Default::default()
            },
            text: Some("S".to_string()),
            ..Default::default()
        };
        let mut state = TerminalShortcutState::default();
        let definitions =
            [
                CommandDefinition::new("toggle_layout", "Toggle Layout", "Layout > Layout")
                    .direct("Super+Shift+S"),
            ];
        let keymap = Keymap::defaults_with(&definitions);

        assert_eq!(
            state.resolve(&event, &keymap),
            (true, Some("toggle_layout".to_string()))
        );
    }
}
