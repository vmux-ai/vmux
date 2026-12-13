use bevy_input::keyboard::KeyCode;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::Key;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_command::{CommandInvocation, Keymap, KeymapOps};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{JobWake, PageMetadata};

use super::{CopyModeKeyMapper, TerminalInput, TerminalPlugin};
use crate::Terminal;
use crate::host::link::LinkPlugin;
use crate::host::mouse::{MousePlugin, TerminalMouseState};
use crate::host::process_control::ProcessControlPlugin;
use crate::host::state::{CopyModeState, TerminalCopyMode, TerminalMode, TerminalShortcutState};
use crate::pid::{Pid, PidIndexSet, PidUrl};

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
            Some(pid) => PidUrl(*pid).page_url(),
            None => TerminalPlugin::url().to_string(),
        };
        if meta.url != next {
            meta.url = next;
        }
    }
}

struct ShortcutResolver<'a>(&'a mut TerminalShortcutState);

impl ShortcutResolver<'_> {
    fn resolve(&mut self, event: &KeyStroke, map: &Keymap) -> (bool, Option<String>) {
        let Some(combo) = TerminalInput::shortcut(event) else {
            return (false, None);
        };
        let now = Instant::now();
        if let Some((_, started)) = self.0.pending_prefix.as_ref()
            && now.duration_since(*started) > Duration::from_millis(map.chord_timeout_ms)
        {
            self.0.pending_prefix = None;
        }

        if let Some((prefix, _)) = self.0.pending_prefix {
            if let Some(cmd) = KeymapOps(map).chord(&prefix, &combo) {
                self.0.pending_prefix = None;
                return (true, Some(cmd));
            }
            self.0.pending_prefix = None;
        }

        if let Some(cmd) = KeymapOps(map).direct(&combo)
            && (combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key)
        {
            return (true, Some(cmd));
        }

        if KeymapOps(map).has_chord_prefix(&combo) {
            self.0.pending_prefix = Some((combo, now));
            return (true, None);
        }

        (false, None)
    }
}

fn term_key(
    trigger: On<vmux_ecs::UiEvent<KeyStroke>>,
    mut terminals: Query<
        (
            &ProcessId,
            &mut TerminalMode,
            &mut TerminalCopyMode,
            &mut TerminalShortcutState,
        ),
        With<Terminal>,
    >,
    keymap: Single<&Keymap>,
    mut command_invocations: MessageWriter<CommandInvocation>,
    user_q: Query<Entity, With<vmux_ecs::team::User>>,
    wake: Option<Res<JobWake>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let event = &trigger.payload;
    let Ok((pid, mut mode, mut copy_mode, mut shortcuts)) = terminals.get_mut(entity) else {
        return;
    };
    let (consumed, command) = ShortcutResolver(&mut shortcuts).resolve(event, &keymap);
    if let Some(id) = command {
        let caller = user_q.single().unwrap_or(Entity::PLACEHOLDER);
        command_invocations.write(CommandInvocation::new(caller, id));
        vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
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
                if !CopyModeKeyMapper(&mut copy_mode).is_active_with(&mode)
                    && let Some(data) = TerminalInput::paste()
                {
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

    if CopyModeKeyMapper(&mut copy_mode).is_active_with(&mode) {
        let key = TerminalInput::key(event);
        let mapped = CopyModeKeyMapper(&mut copy_mode).map_keys(CopyModeKeyInput {
            key: &key,
            key_code: TerminalInput::key_code(&event.code),
            ctrl: event.mods.ctrl,
            shift: event.mods.shift,
        });
        for k in mapped {
            if CopyModeKeyMapper::key_exits(k) {
                CopyModeState(&mut copy_mode).set(false);
                mode.copy_mode = false;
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
            ShortcutResolver(&mut state).resolve(&event, &keymap),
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
            ShortcutResolver(&mut state).resolve(&event, &keymap),
            (true, Some("toggle_layout".to_string()))
        );
    }
}
