use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_contract::layout::pane::LeafPane;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::space::WorkspaceCwd;
use vmux_ecs::ProcessId;
use vmux_transport::ServiceMessageSet;

use crate::LiveTerminal;
use crate::host::input_queue::{InputQueuePlugin, QueueTerminalInput, TerminalProcessIndex};
use crate::host::plugin::TerminalStackSpawnRequest;

pub struct TerminalRequestPlugin;

impl Plugin for TerminalRequestPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(InputQueuePlugin)
            .add_message::<RunShellRequest>()
            .add_message::<TerminalSendRequest>()
            .add_systems(Update, (send, shell).after(ServiceMessageSet));
    }
}

#[derive(Message, Clone)]
pub struct TerminalSendRequest {
    pub text: String,
    pub terminal: Option<String>,
    pub raw_bytes: Option<Vec<u8>>,
}

#[vmux_api::contract(Copy, Eq)]
pub enum ShellMode {
    NewTab,
    Active,
}

#[derive(Message, Clone)]
pub struct RunShellRequest {
    pub command: String,
    pub cwd: String,
    pub mode: ShellMode,
}

fn send(
    mut reader: PopulatedMessageReader<TerminalSendRequest>,
    focus: FocusedStack,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<(Entity, &ProcessId, &ChildOf), LiveTerminal>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
) {
    for request in reader.read() {
        let TerminalSendRequest {
            text,
            terminal,
            raw_bytes,
        } = request.clone();
        let mut target_entity = None;
        if let Some(target) = terminal.as_deref() {
            if let Ok(process_id) = target.parse::<ProcessId>()
                && let Some(entity) = process_index.by_process.get(&process_id).copied()
                && terminals.contains(entity)
            {
                target_entity = Some(entity);
            }
        } else if let Some(stack) = focus.stack {
            for (entity, _, child_of) in &terminals {
                if child_of.get() == stack {
                    target_entity = Some(entity);
                    break;
                }
            }
        }
        let target = target_entity;
        let Some(terminal) = target else {
            continue;
        };
        terminal_inputs.write(QueueTerminalInput {
            terminal,
            data: raw_bytes.unwrap_or_else(|| text.into_bytes()),
        });
    }
}

fn shell(
    mut reader: PopulatedMessageReader<RunShellRequest>,
    focus: FocusedStack,
    panes: Query<Entity, LeafPane>,
    terminals: Query<(Entity, &ProcessId, &ChildOf), LiveTerminal>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
    mut terminal_stack_spawns: Option<MessageWriter<TerminalStackSpawnRequest>>,
) {
    for request in reader.read() {
        let mut input = request.command.as_bytes().to_vec();
        input.push(b'\r');
        let RunShellRequest { cwd, mode, .. } = request.clone();
        if matches!(mode, ShellMode::Active) {
            let mut active_terminal = None;
            if let Some(stack) = focus.stack {
                for (terminal, _, child_of) in &terminals {
                    if child_of.get() == stack {
                        active_terminal = Some(terminal);
                        break;
                    }
                }
            }
            if let Some(terminal) = active_terminal {
                terminal_inputs.write(QueueTerminalInput {
                    terminal,
                    data: input,
                });
                continue;
            }
        }
        let Some(terminal_stack_spawns) = terminal_stack_spawns.as_mut() else {
            continue;
        };
        let Some(pane) = focus.pane.filter(|pane| panes.contains(*pane)) else {
            continue;
        };
        let Ok(cwd) = WorkspaceCwd::try_from(cwd.as_str()) else {
            continue;
        };
        let cwd = Option::from(cwd);
        terminal_stack_spawns.write(TerminalStackSpawnRequest {
            pane,
            cwd,
            shell: None,
            agent_run: false,
            pending_input: Some(input),
            process_id: None,
            activate: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;
    use crate::host::input_queue::PendingInputProbe;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};

    #[test]
    fn shell_command_input_appends_carriage_return() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<RunShellRequest>()
        .add_message::<TerminalStackSpawnRequest>()
        .add_systems(Update, shell);
        let stack = app.world_mut().spawn_empty().id();
        let terminal = app
            .world_mut()
            .spawn((Terminal, ProcessId::default(), ChildOf(stack)))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }));
        app.update();
        app.world_mut().write_message(RunShellRequest {
            command: "echo hi".into(),
            cwd: String::new(),
            mode: ShellMode::Active,
        });
        app.update();

        assert_eq!(
            PendingInputProbe::pending_input(app.world_mut(), terminal),
            vec![b"echo hi\r".to_vec()]
        );
    }
}
