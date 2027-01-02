use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::ProcessId;
use vmux_api::protocol::ProcessInfo;

use super::poll::ProcessPoll;
use super::selection::SelectionProcess;
use super::{
    ProcessDirectory, ProcessExit, ProcessInput, ProcessPid, ProcessShell, ProcessSize,
    ProcessStartedAt, ProcessStepSet, ProcessUpdates,
};
use crate::emulator::{EmulatorResized, ProcessEmulator};
use crate::platform::{KilledPty, PtyReaderDrained, ResizedPty};
use crate::pty::{ProcessPty, PtyBytesWritten};
use crate::runtime::{self, ProcessRuntimeError, RuntimeInbox};
use crate::selection::{CopyModeScrollOp, ProcessCopyMode, ProcessSelection, SelectionBounds};
use crate::shell_integration::ShellDirectory;
use crate::viewport::{
    AlternateScrollBytes, Mode, MouseWheelBytes, ProcessTerminalMode, ProcessViewport, Snapshot,
    Update as ProcessUpdate, ViewportChangedRows,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InteractSet {
    Input,
    Viewport,
    Control,
}

pub(super) struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                InteractSet::Input,
                InteractSet::Viewport,
                InteractSet::Control,
            )
                .chain()
                .in_set(ProcessStepSet::Interact),
        )
        .add_systems(
            Update,
            (subscribe, input, change_directory)
                .chain()
                .in_set(InteractSet::Input),
        )
        .add_systems(
            Update,
            (mouse_wheel, scroll_window, resize)
                .chain()
                .in_set(InteractSet::Viewport),
        )
        .add_systems(
            Update,
            (list, kill, snapshot).chain().in_set(InteractSet::Control),
        );
    }
}

fn subscribe(
    mut requests: Single<&mut RuntimeInbox<runtime::SubscribeRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessDirectory,
        &ProcessInput,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &ProcessCopyMode,
        &mut ProcessTerminalMode,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(id, ..)| **id == request.process_id)
        {
            Some((_, directory, input, updates, mut emulator, copy_mode, mut terminal_mode)) => {
                let receiver = updates.0.subscribe();
                let _ = updates.0.send(ProcessUpdate::Directory {
                    cwd: directory.0.clone(),
                    ready: bool::from(&input.0),
                });
                let current = Mode::from((emulator.0.get().modes, copy_mode.state.is_some()));
                terminal_mode.0 = Some(current);
                let _ = updates.0.send(ProcessUpdate::Mode(current));
                Ok(receiver)
            }
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
        };
        let _ = request.reply.send(result);
    }
}

fn input(
    mut requests: Single<&mut RuntimeInbox<runtime::InputRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessCopyMode,
        &mut ProcessInput,
        &ProcessDirectory,
        &ProcessUpdates,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(id, ..)| **id == request.process_id)
        {
            Some((_, copy_mode, mut input, directory, updates)) => {
                if copy_mode.state.is_none() {
                    let _ = PtyBytesWritten::from((&mut input.0, request.data.as_slice()));
                    let _ = updates.0.send(ProcessUpdate::Directory {
                        cwd: directory.0.clone(),
                        ready: bool::from(&input.0),
                    });
                }
                Ok(())
            }
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
        };
        let _ = request.reply.send(result);
    }
}

fn change_directory(
    mut requests: Single<&mut RuntimeInbox<runtime::DirectoryRequest>>,
    mut poll: ProcessPoll,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = poll
            .processes
            .iter()
            .find(|process| *process.id == request.process_id)
            .map(|process| (process.entity, process.exited.is_some()));
        let result = match found {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, already_exited)) => {
                let became_exited =
                    already_exited || poll.poll_entity(entity).is_none_or(|(exited, _)| exited);
                match (poll.processes.get_mut(entity), poll.meta.get(entity)) {
                    (Ok(mut process), Ok(meta)) => {
                        let (pty, emulator) = (process.pty.0.get(), process.emulator.0.get());
                        let target = Path::new(&request.path);
                        if became_exited
                            || process.copy_mode.state.is_some()
                            || emulator.modes.alt_screen
                        {
                            Err(ProcessRuntimeError::NotAtEmptyShellPrompt)
                        } else if meta.directory.0 != request.cwd {
                            Err(ProcessRuntimeError::DirectoryChanged)
                        } else if !target.is_absolute() || !target.is_dir() {
                            Err(ProcessRuntimeError::DirectoryUnavailable)
                        } else {
                            let drained = pty.pty_rx.is_empty()
                                && PtyReaderDrained::from((
                                    pty.master.as_deref(),
                                    &pty.reader_state,
                                ))
                                .0;
                            String::try_from(ShellDirectory(&process.shell.0, target))
                                .and_then(|cmd| {
                                    PtyBytesWritten::try_from((
                                        &mut process.input.0,
                                        cmd.as_str(),
                                        drained,
                                    ))
                                })
                                .map(|_| {
                                    let _ = process.updates.0.send(ProcessUpdate::Directory {
                                        cwd: meta.directory.0.clone(),
                                        ready: bool::from(&process.input.0),
                                    });
                                })
                        }
                    }
                    _ => Err(ProcessRuntimeError::NotFound(request.process_id)),
                }
            }
        };
        let _ = request.reply.send(result);
    }
}

fn mouse_wheel(
    mut requests: Single<&mut RuntimeInbox<runtime::MouseWheelRequest>>,
    mut processes: Query<(
        Entity,
        &ProcessId,
        &ProcessSize,
        &mut ProcessInput,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
    )>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((
                entity,
                _,
                size,
                mut input,
                updates,
                mut emulator,
                mut selection,
                mut copy_mode,
            )) => {
                let emulator = emulator.0.get();
                let delta = if request.up { 1 } else { -1 };
                if let Some(state) = copy_mode.state.as_mut() {
                    let dims = (size.cols, size.rows);
                    if let Ok(mut vp) = viewports.get_mut(entity)
                        && i32::from(CopyModeScrollOp(
                            dims,
                            state,
                            delta,
                            emulator,
                            &mut input.0,
                            &mut vp,
                        )) != 0
                    {
                        *selection = ProcessSelection::from((&*state, size.cols));
                        let _ = ViewportChangedRows::from((
                            &mut *vp,
                            &*emulator,
                            &mut *selection,
                            &*copy_mode,
                            &updates.0,
                        ));
                    }
                } else {
                    let mode = emulator.modes;
                    let mouse_capture =
                        mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion;
                    if mouse_capture {
                        let bytes = MouseWheelBytes::from((
                            request.up,
                            request.col,
                            request.row,
                            request.modifiers,
                        ))
                        .0;
                        let _ = PtyBytesWritten::from((&mut input.0, bytes.as_slice()));
                    } else if mode.alt_screen && mode.alternate_scroll {
                        let bytes =
                            AlternateScrollBytes::from((request.up, mode.app_cursor_keys)).0;
                        let _ = PtyBytesWritten::from((&mut input.0, bytes));
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn scroll_window(
    mut requests: Single<&mut RuntimeInbox<runtime::ScrollWindowRequest>>,
    mut processes: Query<SelectionProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(p.entity) {
                    vp.following = request.follow;
                    vp.view_top = request.top_row;
                    vp.win_hashes.clear();
                    vp.last_win = None;
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *p.selection,
                        p.copy_mode,
                        &p.updates.0,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn resize(
    mut requests: Single<&mut RuntimeInbox<runtime::ResizeRequest>>,
    mut processes: Query<(
        Entity,
        &ProcessId,
        &mut ProcessSize,
        &mut ProcessPty,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &ProcessUpdates,
    )>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((
                entity,
                _,
                mut size,
                mut pty,
                mut emulator,
                mut selection,
                mut copy_mode,
                updates,
            )) => {
                let (cols, rows) = (request.cols.clamp(1, 1000), request.rows.clamp(1, 500));
                size.cols = cols;
                size.rows = rows;
                let _ = ResizedPty::from((&*pty.0.get(), cols, rows));
                let _ = EmulatorResized::from((emulator.0.get(), cols, rows));
                if let Some(state) = copy_mode.state.as_mut() {
                    let (max_col, max_row) = (cols.saturating_sub(1), rows.saturating_sub(1));
                    state.cursor = (state.cursor.0.min(max_col), state.cursor.1.min(max_row));
                    state.anchor = (
                        state.anchor.0.min(max_col),
                        state.anchor.1.clamp(0, i32::from(max_row)),
                    );
                }
                let range = selection.0.take();
                *selection = ProcessSelection::from((SelectionBounds { cols, rows }, range));
                if let Ok(mut vp) = viewports.get_mut(entity) {
                    vp.line_hashes.clear();
                    vp.win_hashes.clear();
                    vp.last_win = None;
                    let emu = emulator.0.get();
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *selection,
                        &*copy_mode,
                        &updates.0,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn list(
    mut requests: Single<&mut RuntimeInbox<runtime::ListRequest>>,
    processes: Query<(
        &ProcessId,
        &ProcessShell,
        &ProcessDirectory,
        &ProcessSize,
        &ProcessPid,
        &ProcessStartedAt,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let mut values = Vec::new();
        for (id, shell, directory, size, pid, started_at) in &processes {
            values.push(ProcessInfo {
                id: *id,
                shell: shell.0.clone(),
                cwd: directory.0.clone(),
                cols: size.cols,
                rows: size.rows,
                pid: pid.0,
                created_at_secs: started_at.0.elapsed().as_secs(),
            });
        }
        let _ = request.reply.send(values);
    }
}

fn kill(
    mut requests: Single<&mut RuntimeInbox<runtime::KillRequest>>,
    mut processes: Query<(&ProcessId, &mut ProcessPty, &mut ProcessExit)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((_, mut pty, mut exit)) => {
                let code = KilledPty::from(pty.0.get()).0.unwrap_or(-1);
                exit.code.get_or_insert(code);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn snapshot(
    mut requests: Single<&mut RuntimeInbox<runtime::SnapshotRequest>>,
    mut processes: Query<(&ProcessId, &mut ProcessEmulator)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _)| **id == request.process_id)
            .map(|(_, mut emulator)| Snapshot::from(&*emulator.0.get()))
            .ok_or(ProcessRuntimeError::NotFound(request.process_id));
        let _ = request.reply.send(result);
    }
}
