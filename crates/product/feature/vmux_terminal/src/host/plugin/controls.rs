use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use bevy_input::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_cef::prelude::Browsers;
use vmux_contract::event::TerminalUiState;
use vmux_contract::layout::stack::{CloseRequest as StackCloseRequest, FocusRequest, FocusedStack};
use vmux_ecs::{
    DomainSet, KeyboardOwner, PageIdentity, PipelinePlugin, UiStateWrite, clipboard::Clipboard,
};
use vmux_feature::command::{KeyCombo, Keymap, Modifiers};
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::bundles::{OscTitleChanged, ProcessExitedEvent, RestartPty};
use super::update::ServiceSyncSet;
use crate::event::TermTitleEvent;
use crate::host::command::{
    CopyModeRequest, RespawnPaneRequest, SendPrefixRequest, TerminalClearRequest,
    TerminalCloseRequest, TerminalNextRequest, TerminalPrevRequest,
};
use crate::host::input_queue::{QueueTerminalInput, TerminalProcessIndex};
use crate::host::paste_buffer::PushPasteBuffer;
use crate::host::service::TerminalSelectionText;
use crate::host::state::TerminalCopyMode;
use crate::{LiveTerminal, Terminal};

pub(super) struct TerminalControlsPlugin;

impl Plugin for TerminalControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_systems(Update, apply_osc_title.after(ServiceMessageSet))
            .add_systems(Update, clear_osc_title_on_exit.after(ServiceMessageSet))
            .add_systems(
                Update,
                copy_service_selection
                    .after(ServiceMessageSet)
                    .in_set(DomainSet::Command)
                    .in_set(ServiceSyncSet),
            )
            .add_systems(
                Update,
                (
                    close_focused,
                    focus_sibling,
                    clear,
                    enter_copy_mode,
                    send_prefix,
                    respawn_pane,
                )
                    .chain()
                    .in_set(DomainSet::Domain)
                    .after(ServiceSyncSet),
            );
    }
}

#[derive(SystemParam)]
struct TerminalInputTargets<'w, 's> {
    targeted_terminals:
        Query<'w, 's, (&'static ProcessId, &'static ChildOf), (LiveTerminal, With<KeyboardOwner>)>,
    keyboard_targets: Query<'w, 's, (), With<KeyboardOwner>>,
    terminals: Query<'w, 's, (&'static ProcessId, &'static ChildOf), LiveTerminal>,
}

impl TerminalInputTargets<'_, '_> {
    fn resolve(&self, focused_stack: Option<Entity>) -> Vec<ProcessId> {
        Self::resolve_entries(
            !self.keyboard_targets.is_empty(),
            focused_stack,
            self.targeted_terminals
                .iter()
                .map(|(pid, child_of)| (child_of.get(), *pid)),
            self.terminals
                .iter()
                .map(|(pid, child_of)| (child_of.get(), *pid)),
        )
    }

    fn resolve_entries(
        any_keyboard_target_active: bool,
        focused_stack: Option<Entity>,
        targeted_terminal_ids_by_stack: impl IntoIterator<Item = (Entity, ProcessId)>,
        terminal_ids_by_stack: impl IntoIterator<Item = (Entity, ProcessId)>,
    ) -> Vec<ProcessId> {
        let targeted: Vec<(Entity, ProcessId)> =
            targeted_terminal_ids_by_stack.into_iter().collect();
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
                    .filter_map(|(stack, process_id)| {
                        (*stack == focused_stack).then_some(*process_id)
                    })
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
}

fn enter_copy_mode(
    mut requests: PopulatedMessageReader<CopyModeRequest>,
    targets: TerminalInputTargets,
    focus: FocusedStack,
    process_index: Single<&TerminalProcessIndex>,
    mut copy_modes: Query<&mut TerminalCopyMode, With<Terminal>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let target_processes = targets.resolve(focus.stack);
    let active_process_id = target_processes.first().copied();
    for _ in requests.read() {
        if let Some(process_id) = active_process_id {
            if let Some(entity) = process_index.by_process.get(&process_id).copied()
                && let Ok(mut copy_mode) = copy_modes.get_mut(entity)
            {
                copy_mode.active = true;
            }
            service_requests.write(ServiceRequest(ClientMessage::EnterCopyMode { process_id }));
        }
    }
}

fn close_focused(
    mut close_requests: PopulatedMessageReader<TerminalCloseRequest>,
    focus: FocusedStack,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut stack_close_requests: MessageWriter<StackCloseRequest>,
) {
    let terminal_is_focused = focus
        .stack
        .is_some_and(|stack| terminals.iter().any(|child_of| child_of.get() == stack));
    if !terminal_is_focused {
        close_requests.clear();
        return;
    }
    for _ in close_requests.read() {
        stack_close_requests.write(StackCloseRequest);
    }
}

fn focus_sibling(
    mut next_requests: MessageReader<TerminalNextRequest>,
    mut previous_requests: MessageReader<TerminalPrevRequest>,
    focus: FocusedStack,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut stack_focus_requests: MessageWriter<FocusRequest>,
) {
    let terminal_is_focused = focus
        .stack
        .is_some_and(|stack| terminals.iter().any(|child_of| child_of.get() == stack));
    if !terminal_is_focused {
        next_requests.clear();
        previous_requests.clear();
        return;
    }
    for _ in next_requests.read() {
        stack_focus_requests.write(FocusRequest(
            vmux_contract::layout::pane::SiblingDirection::Next,
        ));
    }
    for _ in previous_requests.read() {
        stack_focus_requests.write(FocusRequest(
            vmux_contract::layout::pane::SiblingDirection::Previous,
        ));
    }
}

fn clear(
    mut requests: PopulatedMessageReader<TerminalClearRequest>,
    focus: FocusedStack,
    terminals: Query<(Entity, &ProcessId, &ChildOf), LiveTerminal>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
) {
    let mut terminal = None;
    if let Some(stack) = focus.stack {
        for (entity, _, child_of) in &terminals {
            if child_of.get() == stack {
                terminal = Some(entity);
                break;
            }
        }
    }
    for _ in requests.read() {
        let Some(terminal) = terminal else {
            continue;
        };
        terminal_inputs.write(QueueTerminalInput {
            terminal,
            data: vec![0x0c],
        });
    }
}

fn send_prefix(
    mut requests: PopulatedMessageReader<SendPrefixRequest>,
    targets: TerminalInputTargets,
    focus: FocusedStack,
    process_index: Single<&TerminalProcessIndex>,
    keymap: Option<Single<&Keymap>>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
) {
    let target_processes = targets.resolve(focus.stack);
    let active_terminal = target_processes
        .first()
        .and_then(|pid| process_index.by_process.get(pid).copied());
    let leader = keymap
        .as_deref()
        .and_then(|keymap| keymap.leader)
        .unwrap_or(KeyCombo {
            key: KeyCode::KeyB,
            modifiers: Modifiers {
                ctrl: true,
                ..Default::default()
            },
        });
    let label = leader.key_label();
    let base = if leader.modifiers.ctrl {
        match label.as_bytes() {
            [b @ b'A'..=b'Z'] => Some(b - b'A' + 1),
            b"Space" | b"2" => Some(0x00),
            b"[" => Some(0x1b),
            b"\\" => Some(0x1c),
            b"]" => Some(0x1d),
            b"6" => Some(0x1e),
            b"-" => Some(0x1f),
            _ => None,
        }
    } else if !leader.modifiers.super_key {
        let shift = leader.modifiers.shift;
        match label.as_bytes() {
            [b @ b'A'..=b'Z'] => Some(if shift { *b } else { b.to_ascii_lowercase() }),
            [b @ b'0'..=b'9'] => Some(if shift {
                b")!@#$%^&*("[usize::from(b - b'0')]
            } else {
                *b
            }),
            b"Space" => Some(b' '),
            b"`" => Some(if shift { b'~' } else { b'`' }),
            b"-" => Some(if shift { b'_' } else { b'-' }),
            b"=" => Some(if shift { b'+' } else { b'=' }),
            b"[" => Some(if shift { b'{' } else { b'[' }),
            b"]" => Some(if shift { b'}' } else { b']' }),
            b"\\" => Some(if shift { b'|' } else { b'\\' }),
            b";" => Some(if shift { b':' } else { b';' }),
            b"'" => Some(if shift { b'"' } else { b'\'' }),
            b"," => Some(if shift { b'<' } else { b',' }),
            b"." => Some(if shift { b'>' } else { b'.' }),
            b"/" => Some(if shift { b'?' } else { b'/' }),
            _ => None,
        }
    } else {
        None
    };
    let data = match base {
        Some(byte) if leader.modifiers.alt => vec![0x1b, byte],
        Some(byte) => vec![byte],
        None => Vec::new(),
    };
    if data.is_empty() {
        requests.clear();
        return;
    }
    for _ in requests.read() {
        let Some(terminal) = active_terminal else {
            continue;
        };
        terminal_inputs.write(QueueTerminalInput {
            terminal,
            data: data.clone(),
        });
    }
}

fn respawn_pane(
    mut requests: PopulatedMessageReader<RespawnPaneRequest>,
    focus: FocusedStack,
    terminals: Query<(Entity, &ChildOf), With<Terminal>>,
    mut commands: Commands,
) {
    let target = focus.stack.and_then(|stack| {
        terminals
            .iter()
            .find(|(_, parent)| parent.get() == stack)
            .map(|(entity, _)| entity)
    });
    for _ in requests.read() {
        let Some(entity) = target else {
            continue;
        };
        commands.trigger(RestartPty { entity });
    }
}

fn apply_osc_title(
    mut reader: PopulatedMessageReader<OscTitleChanged>,
    mut commands: Commands,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<(Option<&PageIdentity>, Has<vmux_ecs::ui::UiIpcReady>), With<Terminal>>,
    browsers: Option<NonSend<Browsers>>,
) {
    for ev in reader.read() {
        let Some(entity) = process_index.by_process.get(&ev.process_id).copied() else {
            continue;
        };
        let Ok((current, surface_ready)) = terminals.get(entity) else {
            continue;
        };
        let normalized_title = if ev.title.starts_with('/') && !ev.title.contains(' ') {
            let trimmed = ev.title.trim_end_matches('/');
            let segments: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
            if segments.len() > 2 {
                segments[segments.len() - 2..].join("/")
            } else {
                ev.title.clone()
            }
        } else {
            ev.title.clone()
        };
        if normalized_title.is_empty() {
            if current.is_some() {
                commands.entity(entity).remove::<PageIdentity>();
            }
        } else if current.and_then(|identity| identity.title.as_deref())
            != Some(normalized_title.as_str())
        {
            commands
                .entity(entity)
                .insert(PageIdentity::from(normalized_title.clone()));
        }
        let can_emit = surface_ready
            || browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity));
        if can_emit {
            commands.trigger(UiStateWrite::<TerminalUiState>::from_event(
                entity,
                &TermTitleEvent {
                    title: normalized_title,
                },
            ));
        }
    }
}

fn clear_osc_title_on_exit(
    mut reader: PopulatedMessageReader<ProcessExitedEvent>,
    mut commands: Commands,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<(), (With<Terminal>, With<PageIdentity>)>,
) {
    for ev in reader.read() {
        if let Some(entity) = process_index.by_process.get(&ev.process_id).copied()
            && terminals.contains(entity)
        {
            commands.entity(entity).remove::<PageIdentity>();
        }
    }
}

fn copy_service_selection(
    mut selections: PopulatedMessageReader<TerminalSelectionText>,
    process_index: Single<&TerminalProcessIndex>,
    mut paste_buffers: Option<MessageWriter<PushPasteBuffer>>,
) {
    for selection in selections.read() {
        if process_index.by_process.contains_key(&selection.process_id)
            && !selection.text.is_empty()
        {
            Clipboard::write(selection.text.clone());
            if let Some(ref mut writer) = paste_buffers {
                writer.write(PushPasteBuffer {
                    text: selection.text.clone(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessExited;
    use bevy_ecs::message::Messages;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};

    use super::super::tests::process_id;
    use crate::host::input_queue::InputQueuePlugin;

    #[test]
    fn terminal_input_targets_fallback_to_focused_terminal_in_user_mode() {
        let stack = Entity::from_bits(1);
        let process_id = process_id(7);

        let targets =
            TerminalInputTargets::resolve_entries(false, Some(stack), [], [(stack, process_id)]);

        assert_eq!(targets, vec![process_id]);
    }

    #[test]
    fn terminal_input_targets_do_not_steal_input_from_non_terminal_target() {
        let stack = Entity::from_bits(1);

        let targets =
            TerminalInputTargets::resolve_entries(true, Some(stack), [], [(stack, process_id(7))]);

        assert!(targets.is_empty());
    }

    #[test]
    fn terminal_input_targets_choose_focused_terminal_when_multiple_targets_exist() {
        let stale_stack = Entity::from_bits(1);
        let focused_stack = Entity::from_bits(2);
        let stale_pid = process_id(7);
        let focused_pid = process_id(8);

        let targets = TerminalInputTargets::resolve_entries(
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid), (focused_stack, focused_pid)],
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

        let targets = TerminalInputTargets::resolve_entries(
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid)],
            [(stale_stack, stale_pid), (focused_stack, focused_pid)],
        );

        assert_eq!(targets, vec![focused_pid]);
    }

    #[test]
    fn terminal_input_targets_ignore_stale_targets_when_focus_is_not_terminal() {
        let stale_stack = Entity::from_bits(1);
        let focused_stack = Entity::from_bits(2);
        let stale_pid = process_id(7);

        let targets = TerminalInputTargets::resolve_entries(
            true,
            Some(focused_stack),
            [(stale_stack, stale_pid)],
            [(stale_stack, stale_pid)],
        );

        assert!(targets.is_empty());
    }

    #[test]
    fn apply_osc_title_sets_and_clears() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<OscTitleChanged>()
        .add_systems(Update, apply_osc_title);
        let pid = ProcessId::new();
        let e = app.world_mut().spawn((Terminal, pid)).id();

        app.world_mut()
            .resource_mut::<Messages<OscTitleChanged>>()
            .write(OscTitleChanged {
                process_id: pid,
                title: "claude — repo".to_string(),
            });
        app.update();
        assert_eq!(
            app.world()
                .get::<PageIdentity>(e)
                .and_then(|identity| identity.title.clone()),
            Some("claude — repo".to_string())
        );

        app.world_mut()
            .resource_mut::<Messages<OscTitleChanged>>()
            .write(OscTitleChanged {
                process_id: pid,
                title: String::new(),
            });
        app.update();
        assert!(app.world().get::<PageIdentity>(e).is_none());
    }

    #[test]
    fn clear_osc_title_on_exit_removes_override() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<ProcessExitedEvent>()
        .add_systems(Update, clear_osc_title_on_exit);
        let pid = ProcessId::new();
        let e = app
            .world_mut()
            .spawn((Terminal, pid, PageIdentity::from("working")))
            .id();

        app.world_mut()
            .resource_mut::<Messages<ProcessExitedEvent>>()
            .write(ProcessExitedEvent { process_id: pid });
        app.update();
        assert!(app.world().get::<PageIdentity>(e).is_none());
    }

    #[test]
    fn send_prefix_queues_literal_leader_byte_to_focused_terminal() {
        for (leader_spec, expected) in [
            ("Ctrl+b", vec![0x02]),
            ("Ctrl+a", vec![0x01]),
            ("Ctrl+Space", vec![0x00]),
            ("Alt+a", vec![0x1b, b'a']),
            ("Alt+Shift+a", vec![0x1b, b'A']),
            ("Alt+;", vec![0x1b, b';']),
            ("`", vec![b'`']),
            ("Shift+`", vec![b'~']),
            ("Space", vec![b' ']),
            ("Shift+1", vec![b'!']),
        ] {
            let mut keymap = Keymap::defaults();
            keymap.leader = KeyCombo::parse(leader_spec);
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                InputQueuePlugin,
            ))
            .add_message::<SendPrefixRequest>()
            .add_systems(Update, send_prefix);
            app.world_mut().spawn(keymap);
            let stack = app.world_mut().spawn_empty().id();
            let pid = ProcessId::new();
            let terminal = app.world_mut().spawn((Terminal, pid, ChildOf(stack))).id();
            app.world_mut()
                .spawn(LocalActiveStackBundle::from(ActiveStack {
                    tab: None,
                    pane: None,
                    stack: Some(stack),
                }));
            app.update();

            app.world_mut().write_message(SendPrefixRequest);
            app.update();

            assert_eq!(
                crate::host::input_queue::PendingInputProbe::pending_input(
                    app.world_mut(),
                    terminal
                ),
                [expected]
            );
        }
    }

    #[test]
    fn respawn_pane_triggers_restart_on_exited_terminal() {
        #[derive(Resource, Default)]
        struct Restarted(Vec<Entity>);

        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .init_resource::<Restarted>()
            .add_message::<RespawnPaneRequest>()
            .add_systems(Update, respawn_pane)
            .add_observer(|trigger: On<RestartPty>, mut out: ResMut<Restarted>| {
                out.0.push(trigger.event().entity);
            });
        let stack = app.world_mut().spawn_empty().id();
        let term = app
            .world_mut()
            .spawn((Terminal, ProcessExited, ChildOf(stack)))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }));

        app.world_mut().write_message(RespawnPaneRequest);
        app.update();

        assert_eq!(app.world().resource::<Restarted>().0, vec![term]);
    }
}
