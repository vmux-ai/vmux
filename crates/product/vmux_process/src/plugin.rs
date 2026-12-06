use std::path::Path;
use std::time::{Duration, Instant};

use alacritty_terminal::term::TermMode;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use tokio::sync::broadcast;
use vmux_api::ProcessId;

use inspect::InspectPlugin;
use interact::InteractPlugin;

use crate::driver::emulator::{ProcessEmulator, TerminalEmulator};
use crate::driver::runtime::{self, ProcessCreated, ProcessWake, RuntimeInbox};
use crate::pty::{NativePty, ProcessPty, PtyInputWriter};
use crate::run_marker::RunMarker;
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionControl};
use crate::shell_events::ShellEvent;
use crate::shell_integration::ShellDirectory;
use crate::viewport::{
    ProcessCommandLifecycle, ProcessTerminalMode, ProcessUpdate, ProcessViewport,
    TerminalModeBroadcaster, ViewportControl,
};

mod inspect;
mod interact;
#[cfg(test)]
mod tests;

pub struct ProcessPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProcessStepSet {
    Create,
    Interact,
    Inspect,
    Finish,
}

impl Plugin for ProcessPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((InteractPlugin, InspectPlugin))
            .configure_sets(
                Update,
                (
                    ProcessStepSet::Create,
                    ProcessStepSet::Interact,
                    ProcessStepSet::Inspect,
                    ProcessStepSet::Finish,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (create, ApplyDeferred)
                    .chain()
                    .in_set(ProcessStepSet::Create),
            )
            .add_systems(
                Update,
                (remove, shutdown, ApplyDeferred, poll)
                    .chain()
                    .in_set(ProcessStepSet::Finish),
            )
            .add_systems(vmux_ecs::service::ShutdownComplete, finish_shutdown);
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProcessShell(String);

#[derive(Component, Clone)]
struct ProcessDirectory(String);

struct ProcessDirectoryControl<'a>(&'a ProcessDirectory);

impl ProcessDirectoryControl<'_> {
    fn publish(&self, input: &ProcessInput, updates: &ProcessUpdates) {
        let _ = updates.0.send(ProcessUpdate::Directory {
            cwd: self.0.0.clone(),
            ready: input.0.is_prompt_ready(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_change(
        &self,
        exited: bool,
        shell: &str,
        expected_cwd: &str,
        target: &Path,
        copy_mode: &ProcessCopyMode,
        emulator: &TerminalEmulator,
        pty: &NativePty,
        input: &ProcessInput,
        updates: &ProcessUpdates,
    ) -> Result<(), String> {
        if exited || copy_mode.state.is_some() || emulator.mode().contains(TermMode::ALT_SCREEN) {
            return Err("terminal is not at an empty shell prompt".into());
        }
        if self.0.0 != expected_cwd {
            return Err("terminal directory has changed".into());
        }
        if !target.is_absolute() || !target.is_dir() {
            return Err("terminal directory is unavailable".into());
        }
        let command = ShellDirectory(shell).command(target)?;
        let drained = !pty.has_queued_output() && pty.reader_drained();
        input.0.write_directory_command(&command, drained)?;
        self.publish(input, updates);
        Ok(())
    }
}

#[derive(Component, Clone, Copy)]
struct ProcessSize {
    cols: u16,
    rows: u16,
}

#[derive(Component, Clone, Copy)]
struct ProcessPid(u32);

#[derive(Component, Clone, Copy)]
struct ProcessStartedAt(Instant);

#[derive(Component, Clone)]
struct ProcessUpdates(broadcast::Sender<ProcessUpdate>);

#[derive(Component, Clone)]
struct ProcessInput(PtyInputWriter);

#[derive(Component, Default, Clone, Copy)]
struct ProcessCommandStatus {
    ended_seq: u64,
    last_exit: Option<i32>,
}

#[derive(Component, Default, Clone)]
struct ProcessRunCompletion(Option<RunMarker>);

#[derive(Component, Default, Clone, Copy)]
struct ProcessExit {
    code: Option<i32>,
    reported: bool,
    drain_quiet_since: Option<Instant>,
}

struct ProcessPoller<'a>(&'a mut ProcessExit);

impl ProcessPoller<'_> {
    const PTY_EXIT_QUIET_INTERVAL: Duration = Duration::from_millis(50);

    #[allow(clippy::too_many_arguments)]
    fn poll_process(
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
    ) -> bool {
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
        ViewportControl(viewport).maybe_sync_output(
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
        self.maybe_report_exit(pty_closed, pty, updates);
        pty_closed && self.0.code.is_some()
    }

    fn maybe_report_exit(&mut self, pty_closed: bool, pty: &NativePty, updates: &ProcessUpdates) {
        if self.0.reported {
            return;
        }
        let Some(code) = self.0.code else {
            return;
        };
        let reader_drained = pty_closed || pty.reader_drained();
        if reader_drained && !pty.has_queued_output() {
            let now = Instant::now();
            let quiet_since = *self.0.drain_quiet_since.get_or_insert(now);
            if pty_closed
                || now.saturating_duration_since(quiet_since) >= Self::PTY_EXIT_QUIET_INTERVAL
            {
                self.0.reported = true;
                let _ = updates.0.send(ProcessUpdate::Exited {
                    exit_code: Some(code),
                });
            }
        } else {
            self.0.drain_quiet_since = None;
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
            let (events, markers) = emulator.advance(&data);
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

#[derive(Component)]
struct KeepAfterExit;

#[derive(Component)]
struct Running;

#[derive(Component)]
struct Exited;

#[cfg(test)]
#[derive(Resource)]
struct ReaderSendDelay(Duration);

fn create(
    mut requests: Single<&mut RuntimeInbox<runtime::CreateRequest>>,
    wake: Single<&ProcessWake>,
    existing: Query<&ProcessId, With<ProcessPty>>,
    #[cfg(test)] reader_delay: Option<Res<ReaderSendDelay>>,
    mut commands: Commands,
) {
    #[cfg(test)]
    let delay = reader_delay.map_or(Duration::ZERO, |delay| delay.0);
    #[cfg(not(test))]
    let delay = Duration::ZERO;
    let mut created_ids = Vec::new();
    while let Ok(request) = requests.0.try_recv() {
        let runtime::CreateRequest { launch, reply } = request;
        let exists = existing.iter().any(|id| *id == launch.id) || created_ids.contains(&launch.id);
        let result = if exists {
            Err(format!("process already exists: {}", launch.id))
        } else {
            NativePty::spawn(
                launch.id,
                &launch.command,
                launch.args,
                &launch.cwd,
                launch.env,
                launch.cols,
                launch.rows,
                wake.0.clone(),
                delay,
            )
            .map(|spawned| {
                let (update_tx, _) = broadcast::channel(256);
                let emulator = TerminalEmulator::new(
                    launch.cols,
                    launch.rows,
                    spawned.writer.clone(),
                    update_tx.clone(),
                );
                let created = ProcessCreated {
                    id: launch.id,
                    pid: spawned.pid,
                    updates: update_tx.subscribe(),
                };
                created_ids.push(launch.id);
                let mut entity = commands.spawn((
                    (
                        Name::new(format!("Process {}", launch.id)),
                        launch.id,
                        ProcessShell(launch.command),
                        ProcessDirectory(launch.cwd),
                        ProcessSize {
                            cols: launch.cols,
                            rows: launch.rows,
                        },
                        ProcessPid(spawned.pid),
                        ProcessStartedAt(Instant::now()),
                        ProcessUpdates(update_tx),
                        ProcessInput(spawned.writer),
                        Running,
                    ),
                    (
                        ProcessPty(SyncCell::new(spawned.pty)),
                        ProcessEmulator(SyncCell::new(emulator)),
                        ProcessSelection::default(),
                        ProcessCopyMode::default(),
                        ProcessViewport::default(),
                        ProcessTerminalMode::default(),
                        ProcessCommandStatus::default(),
                        ProcessRunCompletion::default(),
                        ProcessExit::default(),
                    ),
                ));
                if launch.keep_after_exit {
                    entity.insert(KeepAfterExit);
                }
                created
            })
        };
        let _ = reply.send(result);
    }
}

fn remove(
    mut requests: Single<&mut RuntimeInbox<runtime::RemoveRequest>>,
    mut processes: Query<(Entity, &ProcessId, &mut ProcessPty, &mut ProcessExit)>,
    mut commands: Commands,
) {
    while let Ok(request) = requests.0.try_recv() {
        if let Some((entity, _, mut pty, mut exit)) = processes
            .iter_mut()
            .find(|(_, id, _, _)| **id == request.process_id)
        {
            if let Some(code) = pty.0.get().kill() {
                exit.code.get_or_insert(code);
            }
            commands.entity(entity).despawn();
        }
        let _ = request.reply.send(());
    }
}

fn shutdown(
    mut requests: Single<&mut RuntimeInbox<runtime::ShutdownRequest>>,
    mut processes: Query<(Entity, &mut ProcessPty)>,
    mut commands: Commands,
) {
    while let Ok(request) = requests.0.try_recv() {
        for (entity, mut pty) in &mut processes {
            pty.0.get().kill();
            commands.entity(entity).despawn();
        }
        let _ = request.reply.send(());
    }
}

fn finish_shutdown(mut processes: Query<(Entity, &mut ProcessPty)>, mut commands: Commands) {
    for (entity, mut pty) in &mut processes {
        pty.0.get().kill();
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::type_complexity)]
fn poll(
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
    mut commands: Commands,
) {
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
        let exited = ProcessPoller(&mut exit).poll_process(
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
