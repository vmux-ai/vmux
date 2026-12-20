use std::time::{Duration, Instant};

use super::{
    ProcessCommandStatus, ProcessDirectory, ProcessDirectoryControl, ProcessExit, ProcessInput,
    ProcessRawOutput, ProcessRunCompletion, ProcessSize, ProcessUpdates,
};
use crate::driver::emulator::{TerminalEmulator, TerminalEmulatorMut};
use crate::pty::NativePty;
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionControl};
use crate::shell_events::ShellEvent;
use crate::viewport::{
    ProcessCommandLifecycle, ProcessTerminalMode, ProcessUpdate, ProcessViewport,
    TerminalModeBroadcaster, ViewportControl,
};

pub(super) struct ProcessPoller<'a>(pub(super) &'a mut ProcessExit);

impl ProcessPoller<'_> {
    const PTY_EXIT_QUIET_INTERVAL: Duration = Duration::from_millis(50);
    const PTY_EXIT_REAP_INTERVAL: Duration = Duration::from_millis(20);

    #[allow(clippy::too_many_arguments)]
    pub(super) fn poll_process(
        &mut self,
        size: ProcessSize,
        io: (&ProcessInput, &ProcessUpdates, &ProcessRawOutput),
        pty: &mut NativePty,
        emulator: &mut TerminalEmulator,
        state: (
            &mut ProcessSelection,
            &ProcessCopyMode,
            &mut ProcessViewport,
            &mut ProcessTerminalMode,
        ),
        meta: (
            &mut ProcessDirectory,
            &mut ProcessCommandStatus,
            &mut ProcessRunCompletion,
        ),
    ) -> (bool, Option<Duration>) {
        let (input, updates, _) = io;
        let (selection, copy_mode, viewport, terminal_mode) = state;
        let (got_data, pty_closed) = PtyChunkDrainer(self.0).drain_chunks(io, pty, emulator, meta);
        let in_copy_mode = copy_mode.state.is_some();
        if got_data {
            SelectionControl(selection).clear_on_output(in_copy_mode);
            ViewportControl(viewport).mark_output_dirty();
            self.0.drain_quiet_since = None;
        }
        if self.0.code.is_none()
            && let Some(code) = pty.try_wait()
        {
            self.0.code = Some(code);
        }
        let output_delay = ViewportControl(viewport).maybe_sync_output(
            size.rows,
            pty_closed || self.0.code.is_some(),
            got_data,
            &input.0,
            emulator,
            selection,
            copy_mode,
            &updates.0,
        );
        TerminalModeBroadcaster(terminal_mode).maybe_broadcast(
            emulator.mode(),
            in_copy_mode,
            &updates.0,
        );
        let exit_delay = self.maybe_report_exit(pty_closed, pty, updates);
        let exited = pty_closed && self.0.code.is_some();
        let next_wake = if exited {
            None
        } else if pty.has_queued_output() {
            Some(Duration::ZERO)
        } else {
            let pty_reap_delay =
                (pty_closed && self.0.code.is_none()).then_some(Self::PTY_EXIT_REAP_INTERVAL);
            [output_delay, exit_delay, pty_reap_delay]
                .into_iter()
                .flatten()
                .min()
        };
        (exited, next_wake)
    }

    fn maybe_report_exit(
        &mut self,
        pty_closed: bool,
        pty: &NativePty,
        updates: &ProcessUpdates,
    ) -> Option<Duration> {
        if self.0.reported {
            return None;
        }
        let code = self.0.code?;
        let reader_drained = pty_closed || pty.reader_drained();
        if reader_drained && !pty.has_queued_output() {
            let now = Instant::now();
            let quiet_since = *self.0.drain_quiet_since.get_or_insert(now);
            let elapsed = now.saturating_duration_since(quiet_since);
            if pty_closed || elapsed >= Self::PTY_EXIT_QUIET_INTERVAL {
                self.0.reported = true;
                let _ = updates.0.send(ProcessUpdate::Exited {
                    exit_code: Some(code),
                });
                None
            } else {
                Some(Self::PTY_EXIT_QUIET_INTERVAL - elapsed)
            }
        } else {
            self.0.drain_quiet_since = None;
            None
        }
    }
}

struct PtyChunkDrainer<'a>(&'a mut ProcessExit);

impl PtyChunkDrainer<'_> {
    const MAX_PTY_CHUNKS_PER_POLL: usize = 64;

    fn drain_chunks(
        &mut self,
        io: (&ProcessInput, &ProcessUpdates, &ProcessRawOutput),
        pty: &mut NativePty,
        emulator: &mut TerminalEmulator,
        meta: (
            &mut ProcessDirectory,
            &mut ProcessCommandStatus,
            &mut ProcessRunCompletion,
        ),
    ) -> (bool, bool) {
        let (input, updates, raw_output) = io;
        let (directory, command_status, run_completion) = meta;
        let (mut got_data, mut pty_closed, mut remaining, mut drained_after_exit) =
            (false, false, Self::MAX_PTY_CHUNKS_PER_POLL, false);
        loop {
            if remaining == 0 {
                if self.0.code.is_none() {
                    self.0.code = pty.try_wait();
                }
                if self.0.code.is_some() && !drained_after_exit {
                    remaining = pty.queued_chunks();
                    drained_after_exit = true;
                    if remaining == 0 {
                        break;
                    }
                } else {
                    break;
                }
            }
            let data = match pty.try_recv_chunk() {
                Ok(data) => data,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    pty_closed = true;
                    break;
                }
            };
            remaining -= 1;
            if raw_output.0.receiver_count() > 0 {
                let _ = raw_output.0.send(data.clone());
            }
            let (events, markers) = TerminalEmulatorMut(emulator).advance(&data);
            for event in events {
                match event {
                    ShellEvent::Directory(cwd) => directory.0 = cwd,
                    ShellEvent::CommandStart => {
                        input.0.notify_command_start();
                        let _ = updates.0.send(ProcessUpdate::CommandLifecycle(
                            ProcessCommandLifecycle::Started,
                        ));
                    }
                    ShellEvent::CommandEnd(exit_code) => {
                        input.0.notify_command_end();
                        command_status.ended_seq = command_status.ended_seq.wrapping_add(1);
                        command_status.last_exit = exit_code;
                        let _ = updates.0.send(ProcessUpdate::CommandLifecycle(
                            ProcessCommandLifecycle::Ended { exit_code },
                        ));
                    }
                }
                ProcessDirectoryControl(directory).publish(input, updates);
            }
            if let Some(marker) = markers.into_iter().last() {
                run_completion.0 = Some(marker);
            }
            got_data = true;
        }
        (got_data, pty_closed)
    }
}
