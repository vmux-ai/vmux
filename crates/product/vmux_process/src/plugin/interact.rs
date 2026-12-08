use std::path::Path;

use alacritty_terminal::term::TermMode;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::ProcessId;
use vmux_api::protocol::ProcessInfo;

use super::{
    Exited, ProcessCommandStatus, ProcessDirectory, ProcessDirectoryControl, ProcessExit,
    ProcessInput, ProcessPid, ProcessPoller, ProcessRunCompletion, ProcessShell, ProcessSize,
    ProcessStartedAt, ProcessStepSet, ProcessUpdates,
};
use crate::driver::emulator::{ProcessEmulator, TerminalEmulatorMut};
use crate::driver::runtime::{self, RuntimeInbox};
use crate::pty::ProcessPty;
use crate::selection::{
    CopyModeLifecycle, CopyModeScroll, ProcessCopyMode, ProcessSelection, SelectionControl,
    SelectionRead,
};
use crate::viewport::{ProcessTerminalMode, ProcessViewport, ViewportControl};

pub(super) struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                subscribe,
                input,
                change_directory,
                mouse_wheel,
                scroll_window,
                resize,
                list,
                kill,
                snapshot,
                set_selection,
                extend_selection,
                select_word,
                select_line,
                selection_text,
            )
                .chain()
                .in_set(ProcessStepSet::Interact),
        );
    }
}

fn subscribe(
    mut requests: Single<&mut RuntimeInbox<runtime::SubscribeRequest>>,
    processes: Query<(
        &ProcessId,
        &ProcessDirectory,
        &ProcessInput,
        &ProcessUpdates,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes.iter().find(|(id, ..)| **id == request.process_id);
        let result = match found {
            Some((_, directory, input, updates)) => {
                let receiver = updates.0.subscribe();
                ProcessDirectoryControl(directory).publish(input, updates);
                Ok(receiver)
            }
            None => Err(format!("process not found: {}", request.process_id)),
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
        let found = processes.iter().find(|(id, ..)| **id == request.process_id);
        let result = match found {
            Some((_, copy_mode, input, directory, updates)) => {
                if copy_mode.state.is_none() {
                    input.0.write_bytes(&request.data);
                    ProcessDirectoryControl(directory).publish(input, updates);
                }
                Ok(())
            }
            None => Err(format!("process not found: {}", request.process_id)),
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn change_directory(
    mut requests: Single<&mut RuntimeInbox<runtime::DirectoryRequest>>,
    mut processes: Query<(
        (
            &ProcessId,
            &ProcessShell,
            &ProcessSize,
            &ProcessInput,
            &ProcessUpdates,
            Option<&Exited>,
        ),
        (&mut ProcessPty, &mut ProcessEmulator),
        (
            &mut ProcessSelection,
            &ProcessCopyMode,
            &mut ProcessViewport,
            &mut ProcessTerminalMode,
        ),
        (
            &mut ProcessDirectory,
            &mut ProcessCommandStatus,
            &mut ProcessRunCompletion,
            &mut ProcessExit,
        ),
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|((id, _, _, _, _, _), _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((
                (_, shell, size, input, updates, exited),
                (mut pty, mut emulator),
                (mut selection, copy_mode, mut viewport, mut terminal_mode),
                (mut directory, mut command_status, mut run_completion, mut exit),
            )) => {
                let pty = pty.0.get();
                let emulator = emulator.0.get();
                let became_exited = if exited.is_none() {
                    ProcessPoller(&mut exit).poll_process(
                        *size,
                        input,
                        updates,
                        pty,
                        emulator,
                        &mut selection,
                        copy_mode,
                        &mut viewport,
                        &mut terminal_mode,
                        &mut directory,
                        &mut command_status,
                        &mut run_completion,
                    )
                } else {
                    true
                };
                ProcessDirectoryControl(&directory).apply_change(
                    exited.is_some() || became_exited,
                    &shell.0,
                    &request.cwd,
                    Path::new(&request.path),
                    copy_mode,
                    emulator,
                    pty,
                    input,
                    updates,
                )
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn mouse_wheel(
    mut requests: Single<&mut RuntimeInbox<runtime::MouseWheelRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessSize,
        &ProcessInput,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &mut ProcessViewport,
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
                input,
                updates,
                mut emulator,
                mut selection,
                mut copy_mode,
                mut viewport,
            )) => {
                let emulator = emulator.0.get();
                let delta = if request.up { 1 } else { -1 };
                if copy_mode.state.is_some() {
                    if CopyModeScroll(&mut copy_mode).scroll_viewport(
                        delta,
                        emulator,
                        &input.0,
                        size.cols,
                        size.rows,
                        &mut viewport,
                    ) != 0
                    {
                        CopyModeLifecycle(&mut copy_mode).sync_selection(size.cols, &mut selection);
                        ViewportControl(&mut viewport).sync(
                            emulator,
                            &mut selection,
                            &copy_mode,
                            &updates.0,
                        );
                    }
                } else {
                    let mode = emulator.mode();
                    if mode.intersects(TermMode::MOUSE_MODE) {
                        let bytes = ViewportControl::sgr_mouse_wheel_bytes(
                            request.up,
                            request.col,
                            request.row,
                            request.modifiers,
                        );
                        input.0.write_bytes(&bytes);
                    } else if mode.contains(TermMode::ALT_SCREEN)
                        && mode.contains(TermMode::ALTERNATE_SCROLL)
                    {
                        let bytes = ViewportControl::alternate_scroll_bytes(
                            request.up,
                            mode.contains(TermMode::APP_CURSOR),
                        );
                        input.0.write_bytes(bytes);
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn scroll_window(
    mut requests: Single<&mut RuntimeInbox<runtime::ScrollWindowRequest>>,
    mut processes: Query<(
        &ProcessId,
        &ProcessUpdates,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &mut ProcessViewport,
    )>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, updates, mut emulator, mut selection, copy_mode, mut viewport)) => {
                let mut viewport = ViewportControl(&mut viewport);
                viewport.scroll_window(request.top_row, request.follow);
                viewport.sync(emulator.0.get(), &mut selection, copy_mode, &updates.0);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
fn resize(
    mut requests: Single<&mut RuntimeInbox<runtime::ResizeRequest>>,
    mut processes: Query<(
        &ProcessId,
        &mut ProcessSize,
        &mut ProcessPty,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &mut ProcessViewport,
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
                mut size,
                mut pty,
                mut emulator,
                mut selection,
                mut copy_mode,
                mut viewport,
            )) => {
                let (cols, rows) = (request.cols.clamp(1, 1000), request.rows.clamp(1, 500));
                size.cols = cols;
                size.rows = rows;
                pty.0.get().resize(cols, rows);
                TerminalEmulatorMut(emulator.0.get()).resize(cols, rows);
                ViewportControl(&mut viewport).invalidate_on_resize();
                CopyModeLifecycle(&mut copy_mode).clamp_on_resize(cols, rows);
                SelectionControl(&mut selection).clamp_on_resize(cols, rows);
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
        let found = processes
            .iter_mut()
            .find(|(id, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, mut pty, mut exit)) => {
                if let Some(code) = pty.0.get().kill() {
                    exit.code.get_or_insert(code);
                }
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
            .map(|(_, mut emulator)| emulator.0.get().snapshot())
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
type SizedSelectionProcesses<'w, 's> = Query<
    'w,
    's,
    (
        &'static ProcessId,
        &'static ProcessSize,
        &'static ProcessUpdates,
        &'static mut ProcessEmulator,
        &'static mut ProcessSelection,
        &'static ProcessCopyMode,
        &'static mut ProcessViewport,
    ),
>;

#[allow(clippy::type_complexity)]
type SelectionProcesses<'w, 's> = Query<
    'w,
    's,
    (
        &'static ProcessId,
        &'static ProcessUpdates,
        &'static mut ProcessEmulator,
        &'static mut ProcessSelection,
        &'static ProcessCopyMode,
        &'static mut ProcessViewport,
    ),
>;

fn set_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::SetSelectionRequest>>,
    mut processes: SizedSelectionProcesses,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, size, updates, mut emulator, mut selection, copy_mode, mut viewport)) => {
                SelectionControl(&mut selection).set(request.range, size.cols, size.rows);
                let emu = emulator.0.get();
                ViewportControl(&mut viewport).sync(emu, &mut selection, copy_mode, &updates.0);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn extend_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::ExtendSelectionRequest>>,
    mut processes: SizedSelectionProcesses,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, size, updates, mut emulator, mut selection, copy_mode, mut viewport)) => {
                let (c, r) = (request.col, request.row);
                SelectionControl(&mut selection).extend_to(c, r, size.cols, size.rows);
                let emu = emulator.0.get();
                ViewportControl(&mut viewport).sync(emu, &mut selection, copy_mode, &updates.0);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_word(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectWordRequest>>,
    mut processes: SelectionProcesses,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, updates, mut emulator, mut selection, copy_mode, mut viewport)) => {
                let emu = emulator.0.get();
                if SelectionControl(&mut selection).select_word_at(emu, request.col, request.row) {
                    ViewportControl(&mut viewport).sync(emu, &mut selection, copy_mode, &updates.0);
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_line(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectLineRequest>>,
    mut processes: SelectionProcesses,
) {
    while let Ok(request) = requests.0.try_recv() {
        let found = processes
            .iter_mut()
            .find(|(id, _, _, _, _, _)| **id == request.process_id);
        let result = match found {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, updates, mut emulator, mut selection, copy_mode, mut viewport)) => {
                let emu = emulator.0.get();
                if SelectionControl(&mut selection).select_line_at(emu, request.row) {
                    ViewportControl(&mut viewport).sync(emu, &mut selection, copy_mode, &updates.0);
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn selection_text(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectionTextRequest>>,
    mut processes: Query<(&ProcessId, &ProcessSelection, &mut ProcessEmulator)>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = processes
            .iter_mut()
            .find(|(id, _, _)| **id == request.process_id)
            .map(|(_, selection, mut emulator)| {
                SelectionRead(selection)
                    .text(emulator.0.get())
                    .unwrap_or_default()
            })
            .ok_or_else(|| format!("process not found: {}", request.process_id));
        let _ = request.reply.send(result);
    }
}
