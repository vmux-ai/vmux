use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;

use super::{
    Exited, KeepAfterExit, ProcessCommandStatus, ProcessDirectory, ProcessDirectoryControl,
    ProcessExit, ProcessInput, ProcessRunCompletion, ProcessSize, ProcessUpdates, Running,
};
use crate::driver::emulator::{ProcessEmulator, TerminalEmulator, TerminalEmulatorMut};
use crate::driver::runtime::ProcessWake;
use crate::pty::{NativePty, ProcessPty};
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionControl};
use crate::shell_events::ShellEvent;
use crate::viewport::{
    ProcessCommandLifecycle, ProcessTerminalMode, ProcessUpdate, ProcessViewport,
    TerminalModeBroadcaster, ViewportControl,
};

pub(super) struct ProcessPoller<'a>(pub(super) &'a mut ProcessExit);

impl ProcessPoller<'_> {
    const PTY_EXIT_QUIET_INTERVAL: Duration = Duration::from_millis(50);

    #[allow(clippy::too_many_arguments)]
    pub(super) fn poll_process(
        &mut self,
        size: ProcessSize,
        input: &ProcessInput,
        updates: &ProcessUpdates,
        pty: &mut NativePty,
        emulator: &mut TerminalEmulator,
        selection: &mut ProcessSelection,
        copy_mode: &ProcessCopyMode,
        viewport: &mut ProcessViewport,
        terminal_mode: &mut ProcessTerminalMode,
        directory: &mut ProcessDirectory,
        command_status: &mut ProcessCommandStatus,
        run_completion: &mut ProcessRunCompletion,
    ) -> (bool, Option<Duration>) {
        let (got_data, pty_closed) = PtyChunkDrainer(self.0).drain_chunks(
            input,
            updates,
            pty,
            emulator,
            directory,
            command_status,
            run_completion,
        );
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
            match (output_delay, exit_delay) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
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

    #[allow(clippy::too_many_arguments)]
    fn drain_chunks(
        &mut self,
        input: &ProcessInput,
        updates: &ProcessUpdates,
        pty: &mut NativePty,
        emulator: &mut TerminalEmulator,
        directory: &mut ProcessDirectory,
        command_status: &mut ProcessCommandStatus,
        run_completion: &mut ProcessRunCompletion,
    ) -> (bool, bool) {
        let mut got_data = false;
        let mut pty_closed = false;
        let mut remaining = Self::MAX_PTY_CHUNKS_PER_POLL;
        let mut drained_after_exit = false;
        loop {
            if remaining == 0 {
                if self.0.code.is_none()
                    && let Some(code) = pty.try_wait()
                {
                    self.0.code = Some(code);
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
            let (events, markers) = TerminalEmulatorMut(emulator).advance(&data);
            for event in events {
                match event {
                    ShellEvent::Directory(cwd) => {
                        directory.0 = cwd;
                        ProcessDirectoryControl(directory).publish(input, updates);
                    }
                    ShellEvent::CommandStart => {
                        input.0.notify_command_start();
                        ProcessDirectoryControl(directory).publish(input, updates);
                        let _ = updates.0.send(ProcessUpdate::CommandLifecycle(
                            ProcessCommandLifecycle::Started,
                        ));
                    }
                    ShellEvent::CommandEnd(exit_code) => {
                        input.0.notify_command_end();
                        ProcessDirectoryControl(directory).publish(input, updates);
                        command_status.ended_seq = command_status.ended_seq.wrapping_add(1);
                        command_status.last_exit = exit_code;
                        let _ = updates.0.send(ProcessUpdate::CommandLifecycle(
                            ProcessCommandLifecycle::Ended { exit_code },
                        ));
                    }
                }
            }
            for marker in markers {
                run_completion.0 = Some(marker);
            }
            got_data = true;
        }
        (got_data, pty_closed)
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn poll(
    mut processes: Query<
        (
            Entity,
            (&ProcessSize, &ProcessInput, &ProcessUpdates),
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
            Option<&KeepAfterExit>,
        ),
        Without<Exited>,
    >,
    wakes: Query<&ProcessWake>,
    mut commands: Commands,
) {
    let wake_tx = wakes.iter().next().map(|wake| &wake.0);
    for (
        entity,
        (size, input, updates),
        (mut pty, mut emulator),
        (mut selection, copy_mode, mut viewport, mut terminal_mode),
        (mut directory, mut command_status, mut run_completion, mut exit),
        keep_after_exit,
    ) in &mut processes
    {
        let pty = pty.0.get();
        let (exited, next_wake) = ProcessPoller(&mut exit).poll_process(
            *size,
            input,
            updates,
            pty,
            emulator.0.get(),
            &mut selection,
            copy_mode,
            &mut viewport,
            &mut terminal_mode,
            &mut directory,
            &mut command_status,
            &mut run_completion,
        );
        if !exited {
            if let (Some(delay), Some(tx)) = (next_wake, wake_tx) {
                let now = Instant::now();
                if delay.is_zero() {
                    let _ = tx.send(());
                } else if exit.wake_scheduled_until.is_none_or(|until| now >= until)
                    && let Ok(handle) = tokio::runtime::Handle::try_current()
                {
                    exit.wake_scheduled_until = Some(now + delay);
                    let tx = tx.clone();
                    handle.spawn(async move {
                        tokio::time::sleep(delay).await;
                        let _ = tx.send(());
                    });
                }
            }
            continue;
        }
        if keep_after_exit.is_some() {
            pty.drain_reader();
            commands.entity(entity).remove::<Running>().insert(Exited);
            continue;
        }
        pty.kill();
        commands.entity(entity).despawn();
    }
}
