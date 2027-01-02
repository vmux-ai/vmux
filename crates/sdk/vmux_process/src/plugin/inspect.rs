#[cfg(any(test, debug_assertions))]
use std::io::Write;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion};
use vmux_api::{ProcessId, TermLine};

use super::{
    ProcessCommandStatus, ProcessExit, ProcessInput, ProcessRawOutput, ProcessRunCompletion,
    ProcessSize, ProcessStepSet, ProcessUpdates,
};
use crate::capture::CaptureText;
use crate::emulator::{
    EmulatorMetrics, EmulatorRow, ExtractedSelection, ProcessEmulator, SignedSelection, TermRowRef,
};
use crate::grid::CellFlags;
use crate::pty::ProcessPty;
use crate::runtime::{self, ProcessRuntimeError, RuntimeInbox};
use crate::selection::{
    CopyModeKeyApply, CopyModeKeyOutcome, CopyModeSelectionText, CopyModeState, ProcessCopyMode,
    ProcessSelection,
};
use crate::viewport::{Mode, ProcessTerminalMode, ProcessViewport, Update, ViewportChangedRows};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InspectSet {
    CopyMode,
    Emulator,
    Status,
    Debug,
}

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                InspectSet::CopyMode,
                InspectSet::Emulator,
                InspectSet::Status,
                InspectSet::Debug,
            )
                .chain()
                .in_set(ProcessStepSet::Inspect),
        )
        .add_systems(
            Update,
            (enter_copy_mode, exit_copy_mode, copy_mode_key)
                .chain()
                .in_set(InspectSet::CopyMode),
        )
        .add_systems(
            Update,
            (selection_text, output, capture, transcript)
                .chain()
                .in_set(InspectSet::Emulator),
        )
        .add_systems(
            Update,
            (
                count,
                command_exit,
                run_completion,
                exit_code,
                subscribe_output,
            )
                .in_set(InspectSet::Status),
        );
        #[cfg(any(test, debug_assertions))]
        app.add_systems(
            Update,
            (feed_output, is_copy_mode)
                .chain()
                .in_set(InspectSet::Debug),
        );
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct CopyModeProcess {
    entity: Entity,
    id: &'static ProcessId,
    size: &'static ProcessSize,
    input: &'static mut ProcessInput,
    updates: &'static ProcessUpdates,
    emulator: &'static mut ProcessEmulator,
    selection: &'static mut ProcessSelection,
    copy_mode: &'static mut ProcessCopyMode,
    terminal_mode: &'static mut ProcessTerminalMode,
}

fn enter_copy_mode(
    mut requests: Single<&mut RuntimeInbox<runtime::EnterCopyModeRequest>>,
    mut processes: Query<CopyModeProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                p.copy_mode.state = Some(CopyModeState::from((&*emu, p.size.cols, p.size.rows)));
                p.selection.0 = None;
                let mode = Mode::from((emu.modes, p.copy_mode.state.is_some()));
                if p.terminal_mode.0 != Some(mode) {
                    p.terminal_mode.0 = Some(mode);
                    let _ = p.updates.0.send(Update::Mode(mode));
                }
                if let Ok(mut vp) = viewports.get_mut(p.entity) {
                    let upd = &p.updates.0;
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *p.selection,
                        &*p.copy_mode,
                        upd,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn exit_copy_mode(
    mut requests: Single<&mut RuntimeInbox<runtime::ExitCopyModeRequest>>,
    mut processes: Query<CopyModeProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                p.copy_mode.state = None;
                let mode = Mode::from((emu.modes, false));
                if p.terminal_mode.0 != Some(mode) {
                    p.terminal_mode.0 = Some(mode);
                    let _ = p.updates.0.send(Update::Mode(mode));
                }
                if let Ok(mut vp) = viewports.get_mut(p.entity) {
                    let upd = &p.updates.0;
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *p.selection,
                        &*p.copy_mode,
                        upd,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn copy_mode_key(
    mut requests: Single<&mut RuntimeInbox<runtime::CopyModeRequest>>,
    mut processes: Query<CopyModeProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                let was_active = p.copy_mode.state.is_some();
                let apply = CopyModeKeyApply {
                    cols: p.size.cols,
                    rows: p.size.rows,
                };
                let CopyModeKeyOutcome(mode_changed, copied) = match viewports.get_mut(p.entity) {
                    Ok(mut vp) => CopyModeKeyOutcome::from((
                        apply,
                        &mut *p.copy_mode,
                        request.key,
                        &mut *emu,
                        &mut p.input.0,
                        &mut *p.selection,
                        &mut *vp,
                    )),
                    Err(_) => CopyModeKeyOutcome(false, None),
                };
                if was_active {
                    if mode_changed {
                        let mode = Mode::from((emu.modes, p.copy_mode.state.is_some()));
                        if p.terminal_mode.0 != Some(mode) {
                            p.terminal_mode.0 = Some(mode);
                            let _ = p.updates.0.send(Update::Mode(mode));
                        }
                    }
                    if let Ok(mut vp) = viewports.get_mut(p.entity) {
                        let upd = &p.updates.0;
                        let _ = ViewportChangedRows::from((
                            &mut *vp,
                            &*emu,
                            &mut *p.selection,
                            &*p.copy_mode,
                            upd,
                        ));
                    }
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
            .map(|(_, mut emulator)| {
                let emulator = &*emulator.0.get();
                let metrics = EmulatorMetrics::from(emulator);
                let num_lines = metrics.rows;
                let offset = metrics.display_offset;
                let mut rows = Vec::with_capacity(num_lines);
                for row_idx in 0..num_lines {
                    let line = TermLine::from(TermRowRef {
                        emulator,
                        row_idx,
                        offset,
                        preserve_indexed: false,
                    });
                    let mut text = String::new();
                    for span in line.spans {
                        text.push_str(&span.text);
                    }
                    rows.push(text);
                }
                rows.join("\n")
            })
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id))
            .and_then(|(_, mut emulator)| {
                String::try_from(CaptureText(request.options, &*emulator.0.get()))
            });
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
            .map(|(_, mut emulator)| {
                let emulator = &*emulator.0.get();
                let metrics = EmulatorMetrics::from(emulator);
                let num_cols = metrics.cols;
                let (top, bottom) = (metrics.top_line, metrics.bottom_line);
                let mut lines = Vec::new();
                for line_idx in top..=bottom {
                    let Some(row) = EmulatorRow::from((emulator, line_idx)).0 else {
                        continue;
                    };
                    let mut text = String::with_capacity(num_cols);
                    for cell in &row.cells {
                        if (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY {
                            continue;
                        }
                        text.push(cell.ch);
                    }
                    lines.push(text.trim_end().to_string());
                }
                while lines.last().is_some_and(String::is_empty) {
                    lines.pop();
                }
                lines.join("\n")
            })
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
        let _ = request.reply.send(result);
    }
}

#[cfg(any(test, debug_assertions))]
fn feed_output(
    mut requests: Single<&mut RuntimeInbox<runtime::FeedOutputRequest>>,
    mut processes: Query<(
        Entity,
        &ProcessId,
        &mut ProcessInput,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &mut ProcessTerminalMode,
    )>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id);
        let result = match found {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((
                entity,
                _,
                mut input,
                updates,
                mut emulator,
                mut selection,
                copy_mode,
                mut terminal_mode,
            )) => {
                let emulator = emulator.0.get();
                let in_copy_mode = copy_mode.state.is_some();
                let _ = emulator.write(&request.data);
                for reply in emulator.grid.pending_replies.drain(..) {
                    let _ = input.0.writer.get().write_all(&reply);
                }
                if !in_copy_mode {
                    selection.0 = None;
                }
                if let Ok(mut vp) = viewports.get_mut(entity) {
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emulator,
                        &mut *selection,
                        copy_mode,
                        &updates.0,
                    ));
                }
                let mode = Mode::from((emulator.modes, in_copy_mode));
                if terminal_mode.0 != Some(mode) {
                    terminal_mode.0 = Some(mode);
                    let _ = updates.0.send(Update::Mode(mode));
                }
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
        let _ = request.reply.send(result);
    }
}

fn selection_text(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectionTextRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessSize,
        &ProcessSelection,
        &ProcessCopyMode,
        &mut ProcessEmulator,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _, _, _, _)| **id == request.process_id)
            .map(|(_, size, selection, copy_mode, mut emulator)| {
                let emu = &*emulator.0.get();
                copy_mode
                    .state
                    .as_ref()
                    .and_then(|state| CopyModeSelectionText::from((state, emu, size.cols)).0)
                    .or_else(|| {
                        selection.0.and_then(|range| {
                            Option::from(ExtractedSelection(SignedSelection::from(range), emu))
                        })
                    })
                    .unwrap_or_default()
            })
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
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
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
        let _ = request.reply.send(result);
    }
}
