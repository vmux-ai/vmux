use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_contract::ComputeFocusSet;
use vmux_contract::layout::stack::FocusedStack;
use vmux_transport::ServiceRequest;

use super::state::TerminalMode;
use crate::LiveTerminal;

pub(crate) struct FocusReportingPlugin;

impl Plugin for FocusReportingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, report.after(ComputeFocusSet));
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FocusReportState(bool);

fn report(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;
    use bevy_ecs::message::Messages;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, Stack};

    #[test]
    fn focus_reporting_sends_csi_i_and_csi_o_on_focus_transitions() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FocusReportingPlugin,
        ))
        .add_message::<ServiceRequest>();
        let stack_a = app.world_mut().spawn(Stack::default()).id();
        let stack_b = app.world_mut().spawn(Stack::default()).id();
        let pid_a = ProcessId::new();
        let pid_b = ProcessId::new();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                stack: Some(stack_a),
                ..Default::default()
            }));
        app.world_mut().spawn((
            Terminal,
            pid_a,
            TerminalMode {
                mouse_capture: false,
                copy_mode: false,
                focus_reporting: true,
            },
            ChildOf(stack_a),
        ));
        app.world_mut().spawn((
            Terminal,
            pid_b,
            TerminalMode {
                mouse_capture: false,
                copy_mode: false,
                focus_reporting: true,
            },
            ChildOf(stack_b),
        ));
        app.update();
        let initial: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert!(initial.is_empty());

        let mut active = app.world_mut().query::<&mut ActiveStack>();
        active.single_mut(app.world_mut()).unwrap().stack = Some(stack_b);
        app.update();

        let sent: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().any(|req| matches!(
            &req.0,
            ClientMessage::ProcessInput { process_id, data }
            if *process_id == pid_a && data == b"\x1b[O"
        )));
        assert!(sent.iter().any(|req| matches!(
            &req.0,
            ClientMessage::ProcessInput { process_id, data }
            if *process_id == pid_b && data == b"\x1b[I"
        )));
    }
}
