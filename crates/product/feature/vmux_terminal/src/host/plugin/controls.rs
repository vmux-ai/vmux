use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_command::ReadCommandRequests;
use vmux_ecs::event::TerminalUiState;
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_ecs::{KeyboardOwner, PageIdentity, UiStateWrite};
use vmux_layout::stack::{CloseRequest as StackCloseRequest, FocusRequest, FocusedStack};

use super::bundles::{OscTitleChanged, ProcessExitedEvent};
use super::input::resolve_terminal_input_targets;
use super::update::ServiceSyncSet;
use crate::event::TermTitleEvent;
use crate::host::command::{
    CopyModeRequest, TerminalClearRequest, TerminalCloseRequest, TerminalNextRequest,
    TerminalPrevRequest,
};
use crate::host::input_queue::{QueueTerminalInput, TerminalProcessIndex};
use crate::host::state::TerminalCopyMode;
use crate::{ProcessExited, Terminal};

pub(super) struct TerminalControlsPlugin;

impl Plugin for TerminalControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply_osc_title.after(ServiceMessageSet))
            .add_systems(Update, clear_osc_title_on_exit.after(ServiceMessageSet))
            .add_systems(
                Update,
                (navigate_terminals, clear, enter_copy_mode)
                    .chain()
                    .in_set(ReadCommandRequests)
                    .after(ServiceSyncSet),
            );
    }
}

fn enter_copy_mode(
    mut requests: MessageReader<CopyModeRequest>,
    targeted_terminals: Query<
        (&ProcessId, &ChildOf),
        (With<Terminal>, With<KeyboardOwner>, Without<ProcessExited>),
    >,
    keyboard_targets: Query<(), With<KeyboardOwner>>,
    terminals: Query<(&ProcessId, &ChildOf), (With<Terminal>, Without<ProcessExited>)>,
    focus: FocusedStack,
    process_index: Single<&TerminalProcessIndex>,
    mut copy_modes: Query<&mut TerminalCopyMode, With<Terminal>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let target_processes = resolve_terminal_input_targets(
        targeted_terminals
            .iter()
            .map(|(pid, child_of)| (child_of.get(), *pid)),
        !keyboard_targets.is_empty(),
        focus.stack,
        terminals
            .iter()
            .map(|(pid, child_of)| (child_of.get(), *pid)),
    );
    let active_process_id = target_processes.first().copied();
    for _ in requests.read() {
        if let Some(process_id) = active_process_id {
            if let Some(entity) = process_index.get(&process_id)
                && let Ok(mut copy_mode) = copy_modes.get_mut(entity)
            {
                copy_mode.set(true);
            }
            service_requests.write(ServiceRequest(ClientMessage::EnterCopyMode { process_id }));
        }
    }
}

fn navigate_terminals(
    mut close_requests: MessageReader<TerminalCloseRequest>,
    mut next_requests: MessageReader<TerminalNextRequest>,
    mut previous_requests: MessageReader<TerminalPrevRequest>,
    focus: FocusedStack,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut stack_close_requests: MessageWriter<StackCloseRequest>,
    mut stack_focus_requests: MessageWriter<FocusRequest>,
) {
    let terminal_is_focused = focus
        .stack
        .is_some_and(|stack| terminals.iter().any(|child_of| child_of.get() == stack));
    if !terminal_is_focused {
        close_requests.clear();
        next_requests.clear();
        previous_requests.clear();
        return;
    }
    for _ in close_requests.read() {
        stack_close_requests.write(StackCloseRequest);
    }
    for _ in next_requests.read() {
        stack_focus_requests.write(FocusRequest(vmux_layout::target::SiblingDirection::Next));
    }
    for _ in previous_requests.read() {
        stack_focus_requests.write(FocusRequest(
            vmux_layout::target::SiblingDirection::Previous,
        ));
    }
}

fn clear(
    mut requests: MessageReader<TerminalClearRequest>,
    focus: FocusedStack,
    terminals: Query<(Entity, &ProcessId, &ChildOf), (With<Terminal>, Without<ProcessExited>)>,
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

fn apply_osc_title(
    mut reader: MessageReader<OscTitleChanged>,
    mut commands: Commands,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<(Option<&PageIdentity>, Has<vmux_ecs::ui::UiIpcReady>), With<Terminal>>,
    browsers: Option<NonSend<Browsers>>,
) {
    for ev in reader.read() {
        let Some(entity) = process_index.get(&ev.process_id) else {
            continue;
        };
        let Ok((current, surface_ready)) = terminals.get(entity) else {
            continue;
        };
        if ev.title.is_empty() {
            if current.is_some() {
                commands.entity(entity).remove::<PageIdentity>();
            }
        } else if current.and_then(|identity| identity.title.as_deref()) != Some(ev.title.as_str())
        {
            commands
                .entity(entity)
                .insert(PageIdentity::from(ev.title.clone()));
        }
        let can_emit = surface_ready
            || browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity));
        if can_emit {
            commands.trigger(UiStateWrite::<TerminalUiState>::from_event(
                entity,
                &TermTitleEvent {
                    title: ev.title.clone(),
                },
            ));
        }
    }
}

fn clear_osc_title_on_exit(
    mut reader: MessageReader<ProcessExitedEvent>,
    mut commands: Commands,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<(), (With<Terminal>, With<PageIdentity>)>,
) {
    for ev in reader.read() {
        if let Some(entity) = process_index.get(&ev.process_id)
            && terminals.contains(entity)
        {
            commands.entity(entity).remove::<PageIdentity>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

    use crate::host::input_queue::InputQueuePlugin;

    #[test]
    fn apply_osc_title_sets_and_clears() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputQueuePlugin))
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
        app.add_plugins((MinimalPlugins, InputQueuePlugin))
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
}
