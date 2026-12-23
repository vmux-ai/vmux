use std::path::Path;

use alacritty_terminal::term::TermMode;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::ProcessId;
use vmux_api::protocol::ProcessInfo;

use super::poll::ProcessPoll;
use super::{
    ProcessDirectory, ProcessExit, ProcessInput, ProcessPid, ProcessShell, ProcessSize,
    ProcessStartedAt, ProcessStepSet, ProcessUpdates,
};
use crate::emulator::{ProcessEmulator, TerminalText};
use crate::platform::{Platform, ProcessPlatform};
use crate::pty::ProcessPty;
use crate::runtime::{self, RuntimeInbox};
use crate::selection::{CopyModeScrollOp, ProcessCopyMode, ProcessSelection, SelectionBounds};
use crate::shell_integration::ShellDirectory;
use crate::viewport::{ProcessMode, ProcessTerminalMode, ProcessUpdate, ViewportSync};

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
            )
                .chain()
                .in_set(ProcessStepSet::Interact),
        );
    }
}

#[allow(clippy::type_complexity)]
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
                let current =
                    ProcessMode::from((emulator.0.get().mode(), copy_mode.state.is_some()));
                terminal_mode.0 = Some(current);
                let _ = updates.0.send(ProcessUpdate::Mode(current));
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
            None => Err(format!("process not found: {}", request.process_id)),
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
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, already_exited)) => {
                let became_exited =
                    already_exited || poll.poll_entity(entity).is_none_or(|(exited, _)| exited);
                match (
                    poll.processes.get_mut(entity),
                    poll.pty_drain.meta.get(entity),
                ) {
                    (Ok(mut process), Ok((_, directory, _, _))) => {
                        let (pty, emulator) = (process.pty.0.get(), process.emulator.0.get());
                        let target = Path::new(&request.path);
                        if became_exited
                            || process.copy_mode.state.is_some()
                            || emulator.mode().contains(TermMode::ALT_SCREEN)
                        {
                            Err("terminal is not at an empty shell prompt".into())
                        } else if directory.0 != request.cwd {
                            Err("terminal directory has changed".into())
                        } else if !target.is_absolute() || !target.is_dir() {
                            Err("terminal directory is unavailable".into())
                        } else {
                            let drained = pty.pty_rx.is_empty()
                                && Platform::is_pty_reader_drained(
                                    pty.master.as_deref(),
                                    &pty.reader_state,
                                );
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
                    _ => Err(format!("process not found: {}", request.process_id)),
                }
            }
        };
        let _ = request.reply.send(result);
    }
}

#[allow(clippy::type_complexity)]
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
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, size, input, updates, mut emulator, mut selection, mut copy_mode)) => {
                let emulator = emulator.0.get();
                let delta = if request.up { 1 } else { -1 };
                if let Some(state) = copy_mode.state.as_mut() {
                    let op = CopyModeScrollOp {
                        cols: size.cols,
                        rows: size.rows,
                    };
                    if let Ok(mut vp) = viewport_sync.viewports.get_mut(entity)
                        && op.scroll_viewport(state, delta, emulator, &input.0, &mut vp) != 0
                    {
                        selection.0 = state.selection_range(size.cols);
                        viewport_sync.sync(
                            entity,
                            emulator,
                            &mut selection,
                            &copy_mode,
                            &updates.0,
                        );
                    }
                } else {
                    let mode = emulator.mode();
                    if mode.intersects(TermMode::MOUSE_MODE) {
                        let bytes = ProcessMode::sgr_mouse_wheel_bytes(
                            request.up,
                            request.col,
                            request.row,
                            request.modifiers,
                        );
                        input.0.write_bytes(&bytes);
                    } else if mode.contains(TermMode::ALT_SCREEN)
                        && mode.contains(TermMode::ALTERNATE_SCROLL)
                    {
                        let bytes = ProcessMode::alternate_scroll_bytes(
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

fn scroll_window(
    mut requests: Single<&mut RuntimeInbox<runtime::ScrollWindowRequest>>,
    mut processes: SelectionProcesses,
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, updates, mut emulator, mut selection, copy_mode)) => {
                if let Ok(mut viewport) = viewport_sync.viewports.get_mut(entity) {
                    viewport.following = request.follow;
                    viewport.view_top = request.top_row;
                    viewport.win_hashes.clear();
                    viewport.last_win = None;
                }
                viewport_sync.sync(
                    entity,
                    emulator.0.get(),
                    &mut selection,
                    copy_mode,
                    &updates.0,
                );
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
        Entity,
        &ProcessId,
        &mut ProcessSize,
        &mut ProcessPty,
        &mut ProcessEmulator,
        &mut ProcessSelection,
        &mut ProcessCopyMode,
        &ProcessUpdates,
    )>,
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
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
                Platform::resize_pty(pty.0.get(), cols, rows);
                emulator.0.get().resize(cols, rows);
                if let Ok(mut viewport) = viewport_sync.viewports.get_mut(entity) {
                    viewport.line_hashes.clear();
                    viewport.win_hashes.clear();
                    viewport.last_win = None;
                }
                if let Some(state) = copy_mode.state.as_mut() {
                    state.clamp(cols, rows);
                }
                SelectionBounds { cols, rows }.clamp_selection(&mut selection);
                viewport_sync.sync(
                    entity,
                    emulator.0.get(),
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
            None => Err(format!("process not found: {}", request.process_id)),
            Some((_, mut pty, mut exit)) => {
                let code = Platform::kill_pty(pty.0.get()).unwrap_or(-1);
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
        Entity,
        &'static ProcessId,
        &'static ProcessSize,
        &'static ProcessUpdates,
        &'static mut ProcessEmulator,
        &'static mut ProcessSelection,
        &'static ProcessCopyMode,
    ),
>;

#[allow(clippy::type_complexity)]
type SelectionProcesses<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ProcessId,
        &'static ProcessUpdates,
        &'static mut ProcessEmulator,
        &'static mut ProcessSelection,
        &'static ProcessCopyMode,
    ),
>;

fn set_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::SetSelectionRequest>>,
    mut processes: SizedSelectionProcesses,
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, size, updates, mut emulator, mut selection, copy_mode)) => {
                let bounds = SelectionBounds {
                    cols: size.cols,
                    rows: size.rows,
                };
                bounds.set(&mut selection, request.range);
                let emu = emulator.0.get();
                viewport_sync.sync(entity, emu, &mut selection, copy_mode, &updates.0);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn extend_selection(
    mut requests: Single<&mut RuntimeInbox<runtime::ExtendSelectionRequest>>,
    mut processes: SizedSelectionProcesses,
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, size, updates, mut emulator, mut selection, copy_mode)) => {
                let bounds = SelectionBounds {
                    cols: size.cols,
                    rows: size.rows,
                };
                bounds.extend_to(&mut selection, request.col, request.row);
                let emu = emulator.0.get();
                viewport_sync.sync(entity, emu, &mut selection, copy_mode, &updates.0);
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_word(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectWordRequest>>,
    mut processes: SelectionProcesses,
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, updates, mut emulator, mut selection, copy_mode)) => {
                let emu = emulator.0.get();
                if SelectionBounds::select_word_at(&mut selection, emu, request.col, request.row) {
                    viewport_sync.sync(entity, emu, &mut selection, copy_mode, &updates.0);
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
    mut viewport_sync: ViewportSync,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes
            .iter_mut()
            .find(|(_, id, ..)| **id == request.process_id)
        {
            None => Err(format!("process not found: {}", request.process_id)),
            Some((entity, _, updates, mut emulator, mut selection, copy_mode)) => {
                let emu = emulator.0.get();
                if SelectionBounds::select_line_at(&mut selection, emu, request.row) {
                    viewport_sync.sync(entity, emu, &mut selection, copy_mode, &updates.0);
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}
