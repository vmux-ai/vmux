use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::ProcessId;
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion};

use super::{
    ProcessCommandStatus, ProcessExit, ProcessInput, ProcessRawOutput, ProcessRunCompletion,
    ProcessSize, ProcessStepSet, ProcessUpdates,
};
use crate::driver::emulator::{ProcessEmulator, TerminalEmulatorMut};
use crate::driver::runtime::{self, RuntimeInbox};
use crate::pty::ProcessPty;
use crate::selection::{
    CopyModeDispatch, CopyModeLifecycle, CopyModeRead, ProcessCopyMode, ProcessSelection,
    SelectionControl, SelectionRead,
};
use crate::viewport::{
    ProcessTerminalMode, ProcessViewport, TerminalModeBroadcaster, ViewportControl,
};

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                enter_copy_mode,
                exit_copy_mode,
                copy_mode_key,
                selection_text,
                count,
                output,
                capture,
                transcript,
                command_exit,
                run_completion,
                exit_code,
                subscribe_output,
                #[cfg(any(test, debug_assertions))]
                feed_output,
                #[cfg(any(test, debug_assertions))]
                is_copy_mode,
            )
                .chain()
                .in_set(ProcessStepSet::Inspect),
        );
    }
}

#[allow(clippy::type_complexity)]
fn enter_copy_mode(
    mut requests: Single<&mut RuntimeInbox<runtime::EnterCopyModeRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessSize,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &mut ProcessViewport,
        &mut ProcessTerminalMode,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((
                _,
                size,
                updates,
                mut emulator,
                mut selection,
                mut copy_mode,
                mut viewport,
                mut terminal_mode,
            )) => {
                let emulator = emulator.0.get();
                CopyModeLifecycle(&mut copy_mode).enter(
                    emulator,
                    size.cols,
                    size.rows,
                    &mut selection,
                );
                TerminalModeBroadcaster(&mut terminal_mode).maybe_broadcast(
                    emulator.mode(),
                    copy_mode.state.is_some(),
                    &updates.0,
                );
                ViewportControl(&mut viewport).sync(
                    emulator,
                    &mut selection,
                    &copy_mode,
                    &updates.0,
                );
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn exit_copy_mode(
    mut requests: Single<&mut RuntimeInbox<runtime::ExitCopyModeRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &mut ProcessViewport,
        &mut ProcessTerminalMode,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((
                _,
                updates,
                mut emulator,
                mut selection,
                mut copy_mode,
                mut viewport,
                mut terminal_mode,
            )) => {
                let emulator = emulator.0.get();
                CopyModeLifecycle(&mut copy_mode).exit();
                TerminalModeBroadcaster(&mut terminal_mode).maybe_broadcast(
                    emulator.mode(),
                    copy_mode.state.is_some(),
                    &updates.0,
                );
                ViewportControl(&mut viewport).sync(
                    emulator,
                    &mut selection,
                    &copy_mode,
                    &updates.0,
                );
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn copy_mode_key(
    mut requests: Single<&mut RuntimeInbox<runtime::CopyModeRequest>>,
    mut processes: Query<(
        (&ProcessId, &ProcessSize, &ProcessInput, &ProcessUpdates),
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &mut ProcessViewport,
        &mut ProcessTerminalMode,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|((id, _, _, _), _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((
                (_, size, input, updates),
                mut emulator,
                mut selection,
                mut copy_mode,
                mut viewport,
                mut terminal_mode,
            )) => {
                let emulator = emulator.0.get();
                let was_active = copy_mode.state.is_some();
                let (mode_changed, copied) = CopyModeDispatch(&mut copy_mode).apply_key(
                    request.key,
                    emulator,
                    &input.0,
                    size.cols,
                    size.rows,
                    &mut selection,
                    &mut viewport,
                );
                if was_active {
                    if mode_changed {
                        TerminalModeBroadcaster(&mut terminal_mode).maybe_broadcast(
                            emulator.mode(),
                            copy_mode.state.is_some(),
                            &updates.0,
                        );
                    }
                    ViewportControl(&mut viewport).sync(
                        emulator,
                        &mut selection,
                        &copy_mode,
                        &updates.0,
                    );
                }
                Ok(copied)
            }
        };
        let _ = request.reply.send(result);
    }
}

fn count(
    mut requests: Single<&mut RuntimeInbox<runtime::CountRequest>>,
    processes: Query<&ProcessId, With<ProcessPty>>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let _ = request.reply.send(processes.iter().count() as u32);
    }
}

fn output(
    mut requests: Single<&mut RuntimeInbox<runtime::OutputRequest>>,
    mut processes: Query<(&ProcessId, &mut ProcessEmulator)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, mut emulator)| emulator.0.get().visible_text())
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

fn capture(
    mut requests: Single<&mut RuntimeInbox<runtime::CaptureRequest>>,
    mut processes: Query<(&ProcessId, &mut ProcessEmulator)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _)| **id == request.process_id)
            .ok_or_else(|| format!("process not found: {}", request.process_id))
            .and_then(|(_, mut emulator)| emulator.0.get().capture(request.options));
        let _ = request.reply.send(result);
    }
}

fn transcript(
    mut requests: Single<&mut RuntimeInbox<runtime::TranscriptRequest>>,
    mut processes: Query<(&ProcessId, &mut ProcessEmulator)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, mut emulator)| emulator.0.get().full_text())
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

fn command_exit(
    mut requests: Single<&mut RuntimeInbox<runtime::CommandExitRequest>>,
    processes: Query<(&ProcessId, &ProcessCommandStatus)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, status)| AgentCommandExit {
                sequence: status.ended_seq,
                exit: status.last_exit,
            })
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

fn run_completion(
    mut requests: Single<&mut RuntimeInbox<runtime::RunCompletionRequest>>,
    processes: Query<(&ProcessId, &ProcessRunCompletion)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, completion)| match &completion.0 {
                Some(marker) => AgentRunCompletion {
                    token: Some(marker.token.clone()),
                    exit: Some(marker.exit),
                },
                None => AgentRunCompletion {
                    token: None,
                    exit: None,
                },
            })
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

fn exit_code(
    mut requests: Single<&mut RuntimeInbox<runtime::ExitCodeRequest>>,
    processes: Query<(&ProcessId, &ProcessExit)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, exit)| exit.code)
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

#[cfg(any(test, debug_assertions))]
#[allow(clippy::type_complexity)]
fn feed_output(
    mut requests: Single<&mut RuntimeInbox<runtime::FeedOutputRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &mut ProcessViewport,
        &mut ProcessTerminalMode,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((
                _,
                updates,
                mut emulator,
                mut selection,
                copy_mode,
                mut viewport,
                mut terminal_mode,
            )) => {
                let emulator = emulator.0.get();
                let in_copy_mode = copy_mode.state.is_some();
                TerminalEmulatorMut(emulator).advance_term_only(&request.data);
                SelectionControl(&mut selection).clear_on_output(in_copy_mode);
                ViewportControl(&mut viewport).sync(
                    emulator,
                    &mut selection,
                    copy_mode,
                    &updates.0,
                );
                TerminalModeBroadcaster(&mut terminal_mode).maybe_broadcast(
                    emulator.mode(),
                    in_copy_mode,
                    &updates.0,
                );
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

#[cfg(any(test, debug_assertions))]
fn is_copy_mode(
    mut requests: Single<&mut RuntimeInbox<runtime::IsCopyModeRequest>>,
    processes: Query<(&ProcessId, &ProcessCopyMode)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, copy_mode)| copy_mode.state.is_some())
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

type SelectionTextQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static ProcessId,
        &'static ProcessSize,
        &'static ProcessSelection,
        &'static ProcessCopyMode,
        &'static mut ProcessEmulator,
    ),
>;

fn selection_text(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectionTextRequest>>,
    mut processes: SelectionTextQuery,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _, _, _, _)| **id == request.process_id)
            .map(|(_, size, selection, copy_mode, mut emulator)| {
                let emu = emulator.0.get();
                CopyModeRead(copy_mode)
                    .selection_text(emu, size.cols)
                    .or_else(|| SelectionRead(selection).text(emu))
                    .unwrap_or_default()
            })
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

fn subscribe_output(
    mut requests: Single<&mut RuntimeInbox<runtime::SubscribeOutputRequest>>,
    processes: Query<(&ProcessId, &ProcessRawOutput)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, raw_output)| raw_output.0.subscribe())
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}
