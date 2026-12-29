use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::ProcessId;
use vmux_api::protocol::ProcessInfo;

use super::poll::ProcessPoll;
use super::{
    ProcessDirectory, ProcessExit, ProcessInput, ProcessPid, ProcessShell, ProcessSize,
    ProcessStartedAt, ProcessStepSet, ProcessUpdates,
};
use crate::emulator::{CellSelection, ProcessEmulator};
use crate::platform::{KilledPty, PtyReaderDrained, ResizedPty};
use crate::pty::ProcessPty;
use crate::runtime::{self, ProcessRuntimeError, RuntimeInbox};
use crate::selection::{CopyModeScrollOp, ProcessCopyMode, ProcessSelection, SelectionBounds};
use crate::shell_integration::ShellDirectory;
use crate::viewport::{
    Mode, ProcessTerminalMode, ProcessViewport, Snapshot, Update as ProcessUpdate, ViewportFrame,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InteractSet {
    Input,
    Viewport,
    Control,
    Selection,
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
                InteractSet::Selection,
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
        )
        .add_systems(
            Update,
            (set_selection, extend_selection, select_word, select_line)
                .chain()
                .in_set(InteractSet::Selection),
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
                    ready: input.0.is_prompt_ready(),
                });
                let current = Mode::from((emulator.0.get().mode(), copy_mode.state.is_some()));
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
    processes: Query<(
        &ProcessId,
        &ProcessCopyMode,
        &ProcessInput,
        &ProcessDirectory,
        &ProcessUpdates,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter().find(|(id, ..)| **id == request.process_id) {
            Some((_, copy_mode, input, directory, updates)) => {
                if copy_mode.state.is_none() {
                    input.0.write_bytes(&request.data);
                    let _ = updates.0.send(ProcessUpdate::Directory {
                        cwd: directory.0.clone(),
                        ready: input.0.is_prompt_ready(),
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
                    (Ok(mut process), Ok((_, directory, _, _))) => {
                        let (pty, emulator) = (process.pty.0.get(), process.emulator.0.get());
                        let target = Path::new(&request.path);
                        if became_exited
                            || process.copy_mode.state.is_some()
                            || emulator.mode().alt_screen
                        {
                            Err(ProcessRuntimeError::NotAtEmptyShellPrompt)
                        } else if directory.0 != request.cwd {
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
                            ShellDirectory(&process.shell.0)
                                .command(target)
                                .and_then(|cmd| {
                                    process.input.0.write_directory_command(&cmd, drained)
                                })
                                .map(|()| {
                                    let _ = process.updates.0.send(ProcessUpdate::Directory {
                                        cwd: directory.0.clone(),
                                        ready: process.input.0.is_prompt_ready(),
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
        &ProcessInput,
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
            Some((entity, _, size, input, updates, mut emulator, mut selection, mut copy_mode)) => {
                let emulator = emulator.0.get();
                let delta = if request.up { 1 } else { -1 };
                if let Some(state) = copy_mode.state.as_mut() {
                    let dims = (size.cols, size.rows);
                    if let Ok(mut vp) = viewports.get_mut(entity)
                        && i32::from(CopyModeScrollOp(
                            dims, state, delta, emulator, &input.0, &mut vp,
                        )) != 0
                    {
                        *selection = ProcessSelection::from((&*state, size.cols));
                        ViewportFrame::apply(
                            &mut vp,
                            emulator,
                            &mut selection,
                            &copy_mode,
                            &updates.0,
                        );
                    }
                } else {
                    let mode = emulator.mode();
                    let mouse_capture =
                        mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion;
                    if mouse_capture {
                        let bytes = Mode::sgr_mouse_wheel_bytes(
                            request.up,
                            request.col,
                            request.row,
                            request.modifiers,
                        );
                        input.0.write_bytes(&bytes);
                    } else if mode.alt_screen && mode.alternate_scroll {
                        let bytes = Mode::alternate_scroll_bytes(request.up, mode.app_cursor_keys);
                        input.0.write_bytes(bytes);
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
    mut processes: Query<SelectionProcessData>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, _, _, updates, mut emulator, mut selection, copy_mode)) => {
                let emu = emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(entity) {
                    vp.following = request.follow;
                    vp.view_top = request.top_row;
                    vp.win_hashes.clear();
                    vp.last_win = None;
                    ViewportFrame::apply(&mut vp, emu, &mut selection, copy_mode, &updates.0);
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
                emulator.0.get().resize(cols, rows);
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
                    ViewportFrame::apply(&mut vp, emu, &mut selection, &copy_mode, &updates.0);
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

type SelectionProcessData = (
    Entity,
    &'static ProcessId,
    &'static ProcessSize,
    &'static ProcessUpdates,
    &'static mut ProcessEmulator,
    &'static mut ProcessSelection,
    &'static ProcessCopyMode,
);

fn set_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::SetSelectionRequest>>,
    mut processes: Query<SelectionProcessData>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, _, size, updates, mut emulator, mut selection, copy_mode)) => {
                let (cols, rows) = (size.cols, size.rows);
                *selection =
                    ProcessSelection::from((SelectionBounds { cols, rows }, request.range));
                let emu = emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(entity) {
                    ViewportFrame::apply(&mut vp, emu, &mut selection, copy_mode, &updates.0);
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn extend_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::ExtendSelectionRequest>>,
    mut processes: Query<SelectionProcessData>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, _, size, updates, mut emulator, mut selection, copy_mode)) => {
                let (cols, rows) = (size.cols, size.rows);
                *selection = ProcessSelection::from((
                    SelectionBounds { cols, rows },
                    selection.0.take(),
                    request.col,
                    request.row,
                ));
                let emu = emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(entity) {
                    ViewportFrame::apply(&mut vp, emu, &mut selection, copy_mode, &updates.0);
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_word(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectWordRequest>>,
    mut processes: Query<SelectionProcessData>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, _, _, updates, mut emulator, mut selection, copy_mode)) => {
                let emu = emulator.0.get();
                if let Some(range) =
                    Option::from(CellSelection::Word(request.col, request.row, emu))
                {
                    selection.0 = Some(range);
                    if let Ok(mut vp) = viewports.get_mut(entity) {
                        ViewportFrame::apply(&mut vp, emu, &mut selection, copy_mode, &updates.0);
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_line(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectLineRequest>>,
    mut processes: Query<SelectionProcessData>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some((entity, _, _, updates, mut emulator, mut selection, copy_mode)) => {
                let emu = emulator.0.get();
                if let Some(range) = Option::from(CellSelection::Line(request.row, emu)) {
                    selection.0 = Some(range);
                    if let Ok(mut vp) = viewports.get_mut(entity) {
                        ViewportFrame::apply(&mut vp, emu, &mut selection, copy_mode, &updates.0);
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}
