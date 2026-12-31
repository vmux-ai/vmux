use std::io::Write;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use tokio::sync::mpsc::error::TryRecvError;
use vmux_api::ProcessId;

use super::{
    Exited, KeepAfterExit, ProcessCommandStatus, ProcessDirectory, ProcessExit, ProcessInput,
    ProcessRawOutput, ProcessRunCompletion, ProcessShell, ProcessSize, ProcessUpdates,
};
use crate::emulator::{ProcessEmulator, TerminalEmulator};
use crate::platform::PtyReaderDrained;
use crate::pty::{NativePty, ProcessPty};
use crate::run_marker::RunMarkers;
use crate::selection::{ProcessCopyMode, ProcessSelection};
use crate::shell_events::{ParsedShellEvents, ShellEvent};
use crate::shell_integration::ShellInputApplied;
use crate::viewport::{
    CommandLifecycle, Mode, ProcessTerminalMode, ProcessViewport, Update, ViewportFrame,
};

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct PollProcess {
    pub(super) entity: Entity,
    pub(super) id: &'static ProcessId,
    pub(super) shell: &'static ProcessShell,
    pub(super) size: &'static ProcessSize,
    pub(super) input: &'static ProcessInput,
    pub(super) updates: &'static ProcessUpdates,
    pub(super) pty: &'static mut ProcessPty,
    pub(super) emulator: &'static mut ProcessEmulator,
    pub(super) selection: &'static mut ProcessSelection,
    pub(super) copy_mode: &'static ProcessCopyMode,
    pub(super) terminal_mode: &'static mut ProcessTerminalMode,
    pub(super) exit: &'static mut ProcessExit,
    pub(super) keep_after_exit: Option<&'static KeepAfterExit>,
    pub(super) exited: Option<&'static Exited>,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct ProcessOutputMetaRow {
    raw_output: &'static ProcessRawOutput,
    pub(super) directory: &'static mut ProcessDirectory,
    command_status: &'static mut ProcessCommandStatus,
    run_completion: &'static mut ProcessRunCompletion,
}

const MAX_PTY_CHUNKS_PER_POLL: usize = 64;

#[derive(Clone, Copy)]
struct DrainOutcome {
    got_data: bool,
    pty_closed: bool,
}

impl
    From<(
        &mut Query<'_, '_, ProcessOutputMetaRow>,
        Entity,
        (&ProcessInput, &ProcessUpdates),
        &mut NativePty,
        &mut TerminalEmulator,
        &mut ProcessExit,
    )> for DrainOutcome
{
    fn from(
        (meta, entity, (input, updates), pty, emulator, exit): (
            &mut Query<'_, '_, ProcessOutputMetaRow>,
            Entity,
            (&ProcessInput, &ProcessUpdates),
            &mut NativePty,
            &mut TerminalEmulator,
            &mut ProcessExit,
        ),
    ) -> Self {
        let Ok(mut row) = meta.get_mut(entity) else {
            return Self {
                got_data: false,
                pty_closed: false,
            };
        };
        let (mut got_data, mut pty_closed, mut remaining, mut drained_after_exit) =
            (false, false, MAX_PTY_CHUNKS_PER_POLL, false);
        loop {
            if remaining == 0 {
                if exit.code.is_none()
                    && !pty.exited
                    && let Ok(Some(status)) = pty.child.try_wait()
                {
                    pty.exited = true;
                    exit.code = Some(status.exit_code() as i32);
                }
                if exit.code.is_some() && !drained_after_exit {
                    remaining = pty.pty_rx.len();
                    drained_after_exit = true;
                    if remaining == 0 {
                        break;
                    }
                } else {
                    break;
                }
            }
            let data = match pty.pty_rx.try_recv() {
                Ok(data) => data,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    pty_closed = true;
                    break;
                }
            };
            remaining -= 1;
            if row.raw_output.0.receiver_count() > 0 {
                let _ = row.raw_output.0.send(data.clone());
            }
            let _ = emulator.write(&data);
            let events = ParsedShellEvents::from((&mut emulator.shell_events, data.as_slice())).0;
            let markers = RunMarkers::from((&mut emulator.run_marker, data.as_slice())).0;
            for event in events {
                match event {
                    ShellEvent::Directory(cwd) => row.directory.0 = cwd,
                    ShellEvent::CommandStart => {
                        if let Ok(mut shell_input) = input.0.shell_input.lock() {
                            let _ = ShellInputApplied::from((&mut *shell_input, true));
                        }
                        let _ = updates
                            .0
                            .send(Update::CommandLifecycle(CommandLifecycle::Started));
                    }
                    ShellEvent::CommandEnd(exit_code) => {
                        if let Ok(mut shell_input) = input.0.shell_input.lock() {
                            let _ = ShellInputApplied::from((&mut *shell_input, false));
                        }
                        row.command_status.ended_seq = row.command_status.ended_seq.wrapping_add(1);
                        row.command_status.last_exit = exit_code;
                        let _ = updates
                            .0
                            .send(Update::CommandLifecycle(CommandLifecycle::Ended {
                                exit_code,
                            }));
                    }
                }
                let _ = updates.0.send(Update::Directory {
                    cwd: row.directory.0.clone(),
                    ready: bool::from(&input.0),
                });
            }
            if let Some(marker) = markers.into_iter().last() {
                row.run_completion.0 = Some(marker);
            }
            got_data = true;
        }
        Self {
            got_data,
            pty_closed,
        }
    }
}

#[derive(SystemParam)]
pub(super) struct ProcessPoll<'w, 's> {
    pub(super) processes: Query<'w, 's, PollProcess>,
    pub(super) meta: Query<'w, 's, ProcessOutputMetaRow>,
    pub(super) viewports: Query<'w, 's, &'static mut ProcessViewport>,
}

impl ProcessPoll<'_, '_> {
    const PTY_EXIT_QUIET_INTERVAL: Duration = Duration::from_millis(50);
    const PTY_EXIT_REAP_INTERVAL: Duration = Duration::from_millis(20);

    pub(super) fn poll_entity(&mut self, entity: Entity) -> Option<(bool, Option<Duration>)> {
        let Ok(mut process) = self.processes.get_mut(entity) else {
            return None;
        };
        let pty = process.pty.0.get();
        let emulator = process.emulator.0.get();
        let outcome = DrainOutcome::from((
            &mut self.meta,
            entity,
            (process.input, process.updates),
            &mut *pty,
            &mut *emulator,
            &mut *process.exit,
        ));
        let (got_data, pty_closed) = (outcome.got_data, outcome.pty_closed);
        let in_copy_mode = process.copy_mode.state.is_some();
        if got_data {
            if !in_copy_mode {
                process.selection.0 = None;
            }
            if let Ok(mut viewport) = self.viewports.get_mut(entity) {
                viewport.output_dirty = true;
            }
            process.exit.drain_quiet_since = None;
        }
        if process.exit.code.is_none()
            && !pty.exited
            && let Ok(Some(status)) = pty.child.try_wait()
        {
            pty.exited = true;
            process.exit.code = Some(status.exit_code() as i32);
        }
        let flush = pty_closed || process.exit.code.is_some();
        let pace = (process.size.rows, flush, got_data);
        let output_delay = self.viewports.get_mut(entity).ok().and_then(|mut vp| {
            ViewportFrame::try_from((
                &mut *vp,
                pace,
                &process.input.0,
                &*emulator,
                &mut *process.selection,
                process.copy_mode,
                &process.updates.0,
            ))
            .err()
        });
        let mode = Mode::from((emulator.modes, in_copy_mode));
        if process.terminal_mode.0 != Some(mode) {
            process.terminal_mode.0 = Some(mode);
            let _ = process.updates.0.send(Update::Mode(mode));
        }
        let exit_delay =
            Self::maybe_report_exit(&mut process.exit, pty_closed, pty, process.updates);
        let exited = pty_closed && process.exit.code.is_some();
        let next_wake = if exited {
            None
        } else if !pty.pty_rx.is_empty() {
            Some(Duration::ZERO)
        } else {
            let reap =
                (pty_closed && process.exit.code.is_none()).then_some(Self::PTY_EXIT_REAP_INTERVAL);
            [output_delay, exit_delay, reap].into_iter().flatten().min()
        };
        Some((exited, next_wake))
    }

    fn maybe_report_exit(
        exit: &mut ProcessExit,
        pty_closed: bool,
        pty: &NativePty,
        updates: &ProcessUpdates,
    ) -> Option<Duration> {
        if exit.reported {
            return None;
        }
        let code = exit.code?;
        let reader_drained =
            pty_closed || PtyReaderDrained::from((pty.master.as_deref(), &pty.reader_state)).0;
        if reader_drained && pty.pty_rx.is_empty() {
            let now = Instant::now();
            let quiet_since = *exit.drain_quiet_since.get_or_insert(now);
            let elapsed = now.saturating_duration_since(quiet_since);
            if pty_closed || elapsed >= Self::PTY_EXIT_QUIET_INTERVAL {
                exit.reported = true;
                let _ = updates.0.send(Update::Exited {
                    exit_code: Some(code),
                });
                None
            } else {
                Some(Self::PTY_EXIT_QUIET_INTERVAL - elapsed)
            }
        } else {
            exit.drain_quiet_since = None;
            None
        }
    }
}
