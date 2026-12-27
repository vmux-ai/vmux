use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_input::keyboard::Key;
use bevy_input::prelude::*;
use bevy_window::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_api::protocol::{ClientMessage, CopyModeKey, ProcessId};
use vmux_contract::layout::pane::SynchronizePanes;
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::time::Clock;
use vmux_ecs::{JobWake, PageMetadata};
use vmux_feature::command::{ChordLookup, CommandInvocation, Keymap};
use vmux_transport::ServiceRequest;

use super::TerminalPlugin;
use super::input_codec::{BracketedPaste, KeyCodeParser, KeyStrokeCodec};
use crate::host::link::LinkPlugin;
use crate::host::mouse::{MousePlugin, TerminalMouseState};
use crate::host::process_control::ProcessControlPlugin;
use crate::host::state::{TerminalCopyMode, TerminalMode, TerminalShortcutState};
use crate::pid::{Pid, PidIndexSet, PidUrl};
use crate::{ProcessExited, Terminal};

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
    windows: Query<(
        &Window,
        Has<vmux_ecs::Active>,
        Has<vmux_contract::TuiWindow>,
    )>,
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

impl
    From<(
        &mut TerminalShortcutState,
        &KeyStroke,
        &Keymap,
        Option<Instant>,
    )> for ShortcutResolution
{
    fn from(
        (state, event, map, now): (
            &mut TerminalShortcutState,
            &KeyStroke,
            &Keymap,
            Option<Instant>,
        ),
    ) -> Self {
        let Some(combo) = KeyStrokeCodec(event).shortcut() else {
            return Self {
                consumed: false,
                command: None,
            };
        };
        let timeout_ms = if state.repeating {
            map.repeat_timeout_ms
        } else {
            map.chord_timeout_ms
        };
        if let Some(now) = now
            && state.pending_prefix.is_some_and(|(_, started)| {
                now.duration_since(started) > Duration::from_millis(timeout_ms)
            })
        {
            state.pending_prefix = None;
            state.repeating = false;
        }
        if let Some((prefix, started)) = state.pending_prefix {
            if combo.is_bare_escape() {
                state.pending_prefix = None;
                state.repeating = false;
                return Self {
                    consumed: true,
                    command: None,
                };
            }
            let stamp = now.unwrap_or(started);
            if state.repeating {
                if combo == prefix {
                    state.pending_prefix = Some((prefix, stamp));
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
                    state.pending_prefix = Some((prefix, stamp));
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
                    state.pending_prefix = Some((prefix, stamp));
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
        if (combo.modifiers.ctrl || combo.modifiers.alt || combo.modifiers.super_key)
            && let Some(cmd) = map.direct(&combo)
        {
            return Self {
                consumed: true,
                command: Some(cmd),
            };
        }
        if map.has_chord_prefix(&combo) {
            if let Some(now) = now {
                state.pending_prefix = Some((combo, now));
            }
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

#[derive(SystemParam)]
struct SynchronizedInput<'w, 's> {
    tabs: TabHierarchy<'w, 's>,
    synced_tabs: Query<'w, 's, (), With<SynchronizePanes>>,
    service_requests: MessageWriter<'w, ServiceRequest>,
}

impl SynchronizedInput<'_, '_> {
    fn write_bytes(
        &mut self,
        target: Entity,
        primary_pid: ProcessId,
        data: Vec<u8>,
        terminals: &Query<
            (
                Entity,
                &ProcessId,
                &mut TerminalMode,
                &mut TerminalCopyMode,
                &mut TerminalShortcutState,
                Has<ProcessExited>,
            ),
            With<Terminal>,
        >,
    ) {
        if let Some(tab) = self.tabs.entity(target)
            && self.synced_tabs.contains(tab)
        {
            for (term_entity, pid, _, _, _, exited) in terminals {
                if !exited && self.tabs.entity(term_entity) == Some(tab) {
                    self.service_requests
                        .write(ServiceRequest(ClientMessage::ProcessInput {
                            process_id: *pid,
                            data: data.clone(),
                        }));
                }
            }
            return;
        }
        self.service_requests
            .write(ServiceRequest(ClientMessage::ProcessInput {
                process_id: primary_pid,
                data,
            }));
    }
}

fn term_key(
    trigger: On<vmux_ecs::UiEvent<KeyStroke>>,
    mut terminals: Query<
        (
            Entity,
            &ProcessId,
            &mut TerminalMode,
            &mut TerminalCopyMode,
            &mut TerminalShortcutState,
            Has<ProcessExited>,
        ),
        With<Terminal>,
    >,
    keymap: Single<&Keymap>,
    clock: Option<Res<Clock>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
    user_q: Query<Entity, With<vmux_contract::team::User>>,
    wake: Option<Res<JobWake>>,
    mut input: SynchronizedInput,
) {
    let entity = trigger.event_target();
    let event = &trigger.payload;
    let Ok((_, pid, mut mode, mut copy_mode, mut shortcuts, _)) = terminals.get_mut(entity) else {
        return;
    };
    let now = clock.as_deref().map(|clock| clock.now());
    let ShortcutResolution { consumed, command } =
        ShortcutResolution::from((&mut *shortcuts, event, *keymap, now));
    if let Some(id) = command {
        let caller = user_q.single().unwrap_or(Entity::PLACEHOLDER);
        command_invocations.write(CommandInvocation::new(caller, id));
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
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
                let can_paste = !(mode.copy_mode || copy_mode.active);
                if can_paste && let Some(data) = BracketedPaste::from_clipboard() {
                    input.write_bytes(entity, process_id, data, &terminals);
                }
                return;
            }
            "KeyC" => {
                input
                    .service_requests
                    .write(ServiceRequest(ClientMessage::GetSelectionText {
                        process_id,
                    }));
                return;
            }
            _ => return,
        }
    }

    if mode.copy_mode || copy_mode.active {
        let key = KeyStrokeCodec(event).key();
        let mapped = copy_mode.input.map_keys(CopyModeKeyInput {
            key: &key,
            key_code: KeyCodeParser(&event.code).parse(),
            ctrl: event.mods.ctrl,
            shift: event.mods.shift,
        });
        for k in mapped {
            if matches!(k, CopyModeKey::Copy | CopyModeKey::Exit) {
                *copy_mode = TerminalCopyMode::default();
                mode.copy_mode = false;
            }
            input
                .service_requests
                .write(ServiceRequest(ClientMessage::CopyModeKey {
                    process_id,
                    key: k,
                }));
        }
        return;
    }

    let data = KeyStrokeCodec(event).bytes();
    if !data.is_empty() {
        input.write_bytes(entity, process_id, data, &terminals);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::input::KeyModifiers;
    use vmux_feature::command::CommandDefinition;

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
            ShortcutResolution::from((&mut state, &event, &keymap, Some(Instant::now()))),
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
            ShortcutResolution::from((&mut state, &event, &keymap, Some(Instant::now()))),
            ShortcutResolution {
                consumed: true,
                command: Some("toggle_layout".to_string()),
            }
        );
    }

    #[test]
    fn web_terminal_repeatable_chord_stays_armed_and_cancels_on_escape() {
        let mut keymap = Keymap::defaults();
        keymap.register(["select_pane_left", "close_pane"]);
        let leader = vmux_feature::command::KeyCombo::parse("Ctrl+b").unwrap();
        keymap.extend(
            vmux_feature::command::Source::Default,
            [
                vmux_feature::command::Binding {
                    shortcut: vmux_feature::command::Shortcut::Chord(
                        leader,
                        vmux_feature::command::KeyCombo::parse("h").unwrap(),
                    ),
                    command: "select_pane_left".into(),
                    when: None,
                    repeatable: true,
                },
                vmux_feature::command::Binding {
                    shortcut: vmux_feature::command::Shortcut::Chord(
                        leader,
                        vmux_feature::command::KeyCombo::parse("x").unwrap(),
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

        let now = Some(Instant::now());
        let mut state = TerminalShortcutState::default();
        assert_eq!(
            ShortcutResolution::from((&mut state, &ctrl_b, &keymap, now)),
            ShortcutResolution {
                consumed: true,
                command: None,
            }
        );
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap, now)),
            ShortcutResolution {
                consumed: true,
                command: Some("select_pane_left".into()),
            }
        );
        assert!(state.repeating);
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap, now)),
            ShortcutResolution {
                consumed: true,
                command: Some("select_pane_left".into()),
            }
        );
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_esc, &keymap, now)),
            ShortcutResolution {
                consumed: true,
                command: None,
            }
        );
        assert!(!state.repeating);
        assert_eq!(
            ShortcutResolution::from((&mut state, &key_h, &keymap, now)),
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
                        vmux_feature::command::KeyCombo::parse("Ctrl+b").unwrap(),
                        std::time::Instant::now(),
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

    #[test]
    fn synchronized_tab_broadcasts_input_to_all_live_terminals_in_tab() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<CommandInvocation>()
            .add_message::<ServiceRequest>()
            .add_observer(term_key);
        app.world_mut().spawn(Keymap::default());
        let tab = app
            .world_mut()
            .spawn((vmux_contract::layout::tab::Tab::default(), SynchronizePanes))
            .id();
        let pane_a = app
            .world_mut()
            .spawn((vmux_contract::layout::pane::Pane, ChildOf(tab)))
            .id();
        let pane_b = app
            .world_mut()
            .spawn((vmux_contract::layout::pane::Pane, ChildOf(tab)))
            .id();
        let pane_exited = app
            .world_mut()
            .spawn((vmux_contract::layout::pane::Pane, ChildOf(tab)))
            .id();
        let stack_a = app
            .world_mut()
            .spawn((
                vmux_contract::layout::stack::Stack::default(),
                ChildOf(pane_a),
            ))
            .id();
        let stack_b = app
            .world_mut()
            .spawn((
                vmux_contract::layout::stack::Stack::default(),
                ChildOf(pane_b),
            ))
            .id();
        let stack_exited = app
            .world_mut()
            .spawn((
                vmux_contract::layout::stack::Stack::default(),
                ChildOf(pane_exited),
            ))
            .id();
        let pid_a = ProcessId::new();
        let pid_b = ProcessId::new();
        let pid_exited = ProcessId::new();
        let term_a = app
            .world_mut()
            .spawn((
                Terminal,
                pid_a,
                TerminalMode::default(),
                TerminalCopyMode::default(),
                TerminalShortcutState::default(),
                ChildOf(stack_a),
            ))
            .id();
        app.world_mut().spawn((
            Terminal,
            pid_b,
            TerminalMode::default(),
            TerminalCopyMode::default(),
            TerminalShortcutState::default(),
            ChildOf(stack_b),
        ));
        app.world_mut().spawn((
            Terminal,
            pid_exited,
            ProcessExited,
            TerminalMode::default(),
            TerminalCopyMode::default(),
            TerminalShortcutState::default(),
            ChildOf(stack_exited),
        ));

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: term_a,
            payload: KeyStroke {
                key: "a".to_string(),
                code: "KeyA".to_string(),
                text: Some("a".to_string()),
                ..Default::default()
            },
        });

        let sent: Vec<ProcessId> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .filter_map(|req| match req.0 {
                ClientMessage::ProcessInput { process_id, data } if data == b"a" => {
                    Some(process_id)
                }
                _ => None,
            })
            .collect();
        assert_eq!(sent.len(), 2);
        assert!(sent.contains(&pid_a));
        assert!(sent.contains(&pid_b));
        assert!(!sent.contains(&pid_exited));
    }
}
