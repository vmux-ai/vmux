use std::time::{Duration, Instant};

use bevy::{input::keyboard::Key, prelude::*};
use vmux_api::input::KeyStroke;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_command::{ChordLookup, CommandInvocation, Keymap, KeymapOps};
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
        app.add_systems(PreUpdate, (initialize_state, clear_shortcuts_on_blur))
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

fn clear_shortcuts_on_blur(
    windows: Query<(&Window, Has<vmux_ecs::Active>, Has<vmux_ecs::TuiWindow>)>,
    mut terminals: Query<&mut TerminalShortcutState, With<Terminal>>,
) {
    let mut active_blurred = false;
    let mut has_non_tui = false;
    let mut any_focused = false;
    for (window, active, is_tui) in &windows {
        if is_tui {
            continue;
        }
        has_non_tui = true;
        if window.focused {
            any_focused = true;
        } else if active {
            active_blurred = true;
        }
    }
    if !active_blurred && (!has_non_tui || any_focused) {
        return;
    }
    for mut state in &mut terminals {
        if state.pending_prefix.is_some() || state.repeating {
            state.pending_prefix = None;
            state.repeating = false;
        }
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

#[derive(Debug, PartialEq, Eq)]
struct ShortcutResolution {
    consumed: bool,
    command: Option<String>,
}

impl From<(&mut TerminalShortcutState, &KeyStroke, &Keymap)> for ShortcutResolution {
    fn from((state, event, map): (&mut TerminalShortcutState, &KeyStroke, &Keymap)) -> Self {
        let Some(combo) = TerminalInput::shortcut(event) else {
            return Self {
                consumed: false,
                command: None,
            };
        };
        let now = Instant::now();
        let timeout_ms = if state.repeating {
            map.repeat_timeout_ms
        } else {
            map.chord_timeout_ms
        };
        if let Some((_, started)) = state.pending_prefix.as_ref()
            && now.duration_since(*started) > Duration::from_millis(timeout_ms)
        {
            state.pending_prefix = None;
            state.repeating = false;
        }

        if let Some((prefix, _)) = state.pending_prefix {
            if combo.is_bare_escape() {
                state.pending_prefix = None;
                state.repeating = false;
                return Self {
                    consumed: true,
                    command: None,
                };
            }
            if state.repeating {
                if combo == prefix {
                    state.pending_prefix = Some((prefix, now));
                    state.repeating = false;
                    return Self {
                        consumed: true,
                        command: None,
                    };
                }
                if let Some(matched) = ChordLookup::from((map, prefix, combo)).0
                    && matched.repeatable
                    && map.repeat_timeout_ms > 0
                {
                    state.pending_prefix = Some((prefix, now));
                    state.repeating = true;
                    return Self {
                        consumed: true,
                        command: Some(matched.command),
                    };
                }
                state.pending_prefix = None;
                state.repeating = false;
            } else if let Some(matched) = ChordLookup::from((map, prefix, combo)).0 {
                if matched.repeatable && map.repeat_timeout_ms > 0 {
                    state.pending_prefix = Some((prefix, now));
                    state.repeating = true;
                } else {
                    state.pending_prefix = None;
                    state.repeating = false;
                }
                return Self {
                    consumed: true,
                    command: Some(matched.command),
                };
            } else {
                state.pending_prefix = None;
                state.repeating = false;
            }
        }

        if let Some(cmd) = KeymapOps(map).direct(&combo)
            && (combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key)
        {
            return Self {
                consumed: true,
                command: Some(cmd),
            };
        }

        if KeymapOps(map).has_chord_prefix(&combo) {
            state.pending_prefix = Some((combo, now));
            state.repeating = false;
            return Self {
                consumed: true,
                command: None,
            };
        }

        Self {
            consumed: false,
            command: None,
        }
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
    let ShortcutResolution { consumed, command } =
        ShortcutResolution::from((&mut *shortcuts, event, *keymap));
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
            ShortcutResolution::from((&mut state, &event, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: Some("command_bar_edit_page".to_string()),
            }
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
            ShortcutResolution::from((&mut state, &event, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: Some("toggle_layout".to_string()),
            }
        );
    }

    #[test]
    fn web_terminal_repeatable_chord_stays_armed_and_cancels_on_escape() {
        let mut keymap = Keymap::defaults();
        vmux_command::KeymapMut(&mut keymap).register(["select_pane_left", "close_pane"]);
        let leader = vmux_command::KeyCombo::parse("Ctrl+b").unwrap();
        vmux_command::KeymapMut(&mut keymap).extend(
            vmux_command::Source::Default,
            [
                vmux_command::Binding {
                    shortcut: vmux_command::Shortcut::Chord(
                        leader,
                        vmux_command::KeyCombo::parse("h").unwrap(),
                    ),
                    command: "select_pane_left".into(),
                    when: None,
                    repeatable: true,
                },
                vmux_command::Binding {
                    shortcut: vmux_command::Shortcut::Chord(
                        leader,
                        vmux_command::KeyCombo::parse("x").unwrap(),
                    ),
                    command: "close_pane".into(),
                    when: None,
                    repeatable: false,
                },
            ],
        );
        let ctrl_b = KeyStroke {
            key: "b".into(),
            code: "KeyB".into(),
            mods: KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let key_h = KeyStroke {
            key: "h".into(),
            code: "KeyH".into(),
            ..Default::default()
        };
        let key_esc = KeyStroke {
            key: "Escape".into(),
            code: "Escape".into(),
            ..Default::default()
        };

        let mut state = TerminalShortcutState::default();
        assert_eq!(
            ShortcutResolution::from((&mut state, &ctrl_b, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: None,
            }
        );
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: Some("select_pane_left".into()),
            }
        );
        assert!(state.repeating);
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: Some("select_pane_left".into()),
            }
        );
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_esc, &keymap)),
            ShortcutResolution {
                consumed: true,
                command: None,
            }
        );
        assert!(!state.repeating);
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap)),
            ShortcutResolution {
                consumed: false,
                command: None,
            }
        );
    }

    #[test]
    fn web_terminal_shortcuts_clear_on_window_blur() {
        let mut app = App::new();
        app.add_systems(PreUpdate, clear_shortcuts_on_blur);
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let terminal = app
            .world_mut()
            .spawn((
                Terminal,
                TerminalShortcutState {
                    pending_prefix: Some((
                        vmux_command::KeyCombo::parse("Ctrl+b").unwrap(),
                        Instant::now(),
                    )),
                    repeating: true,
                },
            ))
            .id();
        app.update();
        let state = app.world().get::<TerminalShortcutState>(terminal).unwrap();
        assert!(state.pending_prefix.is_some());
        assert!(state.repeating);

        app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
        app.update();
        let state = app.world().get::<TerminalShortcutState>(terminal).unwrap();
        assert!(state.pending_prefix.is_none());
        assert!(!state.repeating);
    }
}
