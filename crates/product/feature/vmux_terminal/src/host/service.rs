use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{CommandLifecycleKind, ProcessId, ProcessInfo};
use vmux_api::{TermCursor, TermLine, TermSelectionRange};
use vmux_contract::event::TermViewportPatch;
use vmux_transport::{ServiceMessagePlugin, ServiceMessageSet};

use super::input_queue::TerminalProcessIndex;
use super::plugin::{CommandLifecycleEvent, OscTitleChanged, ProcessExitedEvent};
use super::state::{TerminalCopyMode, TerminalMode};
use crate::Terminal;

#[vmux_api::service_message(ProcessCreated)]
pub(crate) struct TerminalProcessCreated {
    pub process_id: ProcessId,
    pub pid: u32,
}

#[vmux_api::service_message(ProcessCreateFailed)]
pub(crate) struct TerminalProcessCreateFailed {
    pub process_id: ProcessId,
    pub reason: String,
}

#[vmux_api::service_message(ProcessOutput)]
pub(crate) struct TerminalProcessOutput {
    pub process_id: ProcessId,
    pub data: Vec<u8>,
}

#[derive(Message)]
pub(crate) struct TerminalViewportUpdate {
    pub process_id: ProcessId,
    pub patch: TermViewportPatch,
    pub request_snapshot_if_hidden: bool,
}

#[vmux_api::service_message(Error)]
pub(crate) struct TerminalServiceError {
    pub message: String,
}

#[vmux_api::service_message(SelectionText)]
pub(crate) struct TerminalSelectionText {
    pub process_id: ProcessId,
    pub text: String,
}

#[vmux_api::service_message(ClipboardWrite)]
pub(crate) struct TerminalClipboardWrite {
    pub process_id: ProcessId,
    pub text: String,
}

#[vmux_api::service_message(ViewportPatch)]
struct ProcessViewportPatch {
    process_id: ProcessId,
    changed_lines: Vec<(u32, TermLine)>,
    cursor: TermCursor,
    cols: u16,
    rows: u16,
    selection: Option<TermSelectionRange>,
    copy_mode: bool,
    full: bool,
    first_row: u32,
    total_rows: u32,
    alt: bool,
    mouse: bool,
    evicted_total: u64,
}

#[vmux_api::service_message(Snapshot)]
struct ProcessSnapshot {
    process_id: ProcessId,
    lines: Vec<TermLine>,
    cursor: TermCursor,
    cols: u16,
    rows: u16,
}

#[vmux_api::service_message(ProcessExited)]
struct ProcessExitedInput {
    process_id: ProcessId,
}

#[vmux_api::service_message(ProcessTitle)]
struct ProcessTitleInput {
    process_id: ProcessId,
    title: String,
}

#[vmux_api::service_message(CommandLifecycle)]
struct ProcessCommandLifecycle {
    process_id: ProcessId,
    kind: CommandLifecycleKind,
}

#[vmux_api::service_message(ProcessList)]
struct ProcessListInput {
    processes: Vec<ProcessInfo>,
}

#[vmux_api::service_message(Bell)]
struct ProcessBell {
    process_id: ProcessId,
}

#[vmux_api::service_message(TerminalMode)]
struct ProcessTerminalMode {
    process_id: ProcessId,
    mouse_capture: bool,
    copy_mode: bool,
    focus_reporting: bool,
}

pub(crate) struct ServiceIngressPlugin;

impl Plugin for ServiceIngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ServiceMessagePlugin::<TerminalProcessCreated>::default(),
            ServiceMessagePlugin::<TerminalProcessCreateFailed>::default(),
            ServiceMessagePlugin::<TerminalProcessOutput>::default(),
            ServiceMessagePlugin::<ProcessViewportPatch>::default(),
            ServiceMessagePlugin::<ProcessSnapshot>::default(),
            ServiceMessagePlugin::<ProcessExitedInput>::default(),
            ServiceMessagePlugin::<ProcessTitleInput>::default(),
            ServiceMessagePlugin::<ProcessCommandLifecycle>::default(),
            ServiceMessagePlugin::<ProcessListInput>::default(),
            ServiceMessagePlugin::<TerminalServiceError>::default(),
            ServiceMessagePlugin::<TerminalSelectionText>::default(),
            ServiceMessagePlugin::<TerminalClipboardWrite>::default(),
            ServiceMessagePlugin::<ProcessBell>::default(),
            ServiceMessagePlugin::<ProcessTerminalMode>::default(),
        ))
        .add_message::<TerminalViewportUpdate>()
        .add_systems(
            Update,
            (
                project_viewport_patches,
                project_snapshots,
                project_process_exits,
                project_process_titles,
                project_command_lifecycle,
                project_process_list,
                project_bells,
                project_modes,
            )
                .in_set(ServiceMessageSet)
                .chain(),
        );
    }
}

fn project_viewport_patches(
    mut patches: PopulatedMessageReader<ProcessViewportPatch>,
    mut updates: MessageWriter<TerminalViewportUpdate>,
) {
    for patch in patches.read() {
        updates.write(TerminalViewportUpdate {
            process_id: patch.process_id,
            patch: TermViewportPatch {
                changed_lines: patch.changed_lines.clone(),
                cursor: patch.cursor.clone(),
                cols: patch.cols,
                rows: patch.rows,
                selection: patch.selection,
                copy_mode: patch.copy_mode,
                full: patch.full,
                first_row: patch.first_row,
                total_rows: patch.total_rows,
                alt: patch.alt,
                mouse: patch.mouse,
                evicted_total: patch.evicted_total,
            },
            request_snapshot_if_hidden: true,
        });
    }
}

fn project_snapshots(
    mut snapshots: PopulatedMessageReader<ProcessSnapshot>,
    mut updates: MessageWriter<TerminalViewportUpdate>,
) {
    for snapshot in snapshots.read() {
        updates.write(TerminalViewportUpdate {
            process_id: snapshot.process_id,
            patch: TermViewportPatch {
                changed_lines: snapshot
                    .lines
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(index, line)| (index as u32, line))
                    .collect(),
                cursor: snapshot.cursor.clone(),
                cols: snapshot.cols,
                rows: snapshot.rows,
                selection: None,
                copy_mode: false,
                full: true,
                first_row: 0,
                total_rows: u32::from(snapshot.rows),
                alt: false,
                mouse: false,
                evicted_total: 0,
            },
            request_snapshot_if_hidden: false,
        });
    }
}

fn project_process_exits(
    mut inbound: PopulatedMessageReader<ProcessExitedInput>,
    mut exited: MessageWriter<ProcessExitedEvent>,
) {
    for message in inbound.read() {
        exited.write(ProcessExitedEvent {
            process_id: message.process_id,
        });
    }
}

fn project_process_titles(
    mut inbound: PopulatedMessageReader<ProcessTitleInput>,
    mut titles: MessageWriter<OscTitleChanged>,
) {
    for message in inbound.read() {
        titles.write(OscTitleChanged {
            process_id: message.process_id,
            title: message.title.clone(),
        });
    }
}

fn project_command_lifecycle(
    mut inbound: PopulatedMessageReader<ProcessCommandLifecycle>,
    mut lifecycle: MessageWriter<CommandLifecycleEvent>,
) {
    for message in inbound.read() {
        lifecycle.write(CommandLifecycleEvent {
            process_id: message.process_id,
            kind: message.kind.clone(),
        });
    }
}

fn project_process_list(
    mut inbound: PopulatedMessageReader<ProcessListInput>,
    mut snapshots: MessageWriter<super::process_monitor::ServiceProcessSnapshot>,
) {
    for message in inbound.read() {
        snapshots.write(super::process_monitor::ServiceProcessSnapshot(
            message.processes.clone(),
        ));
    }
}

fn project_bells(
    mut inbound: PopulatedMessageReader<ProcessBell>,
    mut bells: MessageWriter<vmux_contract::notify::BellReceived>,
) {
    for message in inbound.read() {
        bells.write(vmux_contract::notify::BellReceived {
            process_id: message.process_id,
        });
    }
}

fn project_modes(
    mut inbound: PopulatedMessageReader<ProcessTerminalMode>,
    process_index: Single<&TerminalProcessIndex>,
    mut terminals: Query<(&mut TerminalMode, &mut TerminalCopyMode), With<Terminal>>,
) {
    for inbound in inbound.read() {
        let Some(entity) = process_index.by_process.get(&inbound.process_id).copied() else {
            continue;
        };
        let Ok((mut mode, mut copy_mode_state)) = terminals.get_mut(entity) else {
            continue;
        };
        *mode = TerminalMode {
            mouse_capture: inbound.mouse_capture,
            copy_mode: inbound.copy_mode,
            focus_reporting: inbound.focus_reporting,
        };
        if inbound.copy_mode {
            copy_mode_state.active = true;
        } else {
            *copy_mode_state = TerminalCopyMode::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_api::protocol::ServiceMessage;
    use vmux_transport::ServiceInbound;

    #[test]
    fn transport_envelopes_become_terminal_messages() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            super::super::input_queue::InputQueuePlugin,
            ServiceIngressPlugin,
        ))
        .add_message::<ServiceInbound>()
        .add_message::<ProcessExitedEvent>()
        .add_message::<crate::process_monitor::ServiceProcessSnapshot>()
        .add_message::<CommandLifecycleEvent>()
        .add_message::<OscTitleChanged>()
        .add_message::<vmux_contract::notify::BellReceived>();
        let process_id = ProcessId([7; 16]);
        let terminal = app
            .world_mut()
            .spawn((
                Terminal,
                process_id,
                TerminalMode::default(),
                TerminalCopyMode::default(),
            ))
            .id();
        app.world_mut()
            .write_message(ServiceInbound(ServiceMessage::ProcessCreated {
                process_id,
                pid: 4242,
            }));
        app.world_mut()
            .write_message(ServiceInbound(ServiceMessage::TerminalMode {
                process_id,
                mouse_capture: true,
                copy_mode: true,
                alt_screen: true,
                focus_reporting: true,
            }));

        app.update();

        let created = app
            .world_mut()
            .resource_mut::<Messages<TerminalProcessCreated>>()
            .drain()
            .collect::<Vec<_>>();
        let mode = app.world().get::<TerminalMode>(terminal).unwrap();
        let copy_mode = app.world().get::<TerminalCopyMode>(terminal).unwrap();
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].process_id, process_id);
        assert_eq!(created[0].pid, 4242);
        assert!(mode.mouse_capture);
        assert!(mode.copy_mode);
        assert!(mode.focus_reporting);
        assert!(copy_mode.active);
    }
}
