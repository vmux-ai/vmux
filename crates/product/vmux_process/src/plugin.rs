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
use crate::selection::{ProcessCopyMode, ProcessSelection};
use crate::shell_integration::ShellDirectory;
#[cfg(test)]
use crate::viewport::ProcessCommandLifecycle;
use crate::viewport::{ProcessTerminalMode, ProcessUpdate, ProcessViewport};

mod inspect;
mod interact;
mod poll;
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
struct ProcessRawOutput(broadcast::Sender<Vec<u8>>);

#[derive(Component, Clone)]
struct ProcessInput(PtyInputWriter);

#[derive(Component, Default, Clone, Copy)]
struct ProcessCommandStatus {
    ended_seq: u64,
    last_exit: Option<i32>,
}

#[derive(Component, Default, Clone)]
struct ProcessRunCompletion(Option<RunMarker>);

#[derive(Component, Default, Clone)]
struct ProcessExit {
    code: Option<i32>,
    reported: bool,
    drain_quiet_since: Option<Instant>,
    wake_scheduled: Option<(Instant, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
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
        let (cols, rows) = (
            launch.cols.clamp(1, TerminalEmulator::MAX_COLS),
            launch.rows.clamp(1, TerminalEmulator::MAX_ROWS),
        );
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
                cols,
                rows,
                wake.0.clone(),
                delay,
            )
            .map(|spawned| {
                let (update_tx, _) = broadcast::channel(256);
                let (raw_output_tx, _) = broadcast::channel(256);
                let history_limit = launch
                    .history_limit
                    .unwrap_or(TerminalEmulator::DEFAULT_HISTORY_LIMIT);
                let emulator = TerminalEmulator::with_history_limit(
                    cols,
                    rows,
                    history_limit,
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
                        ProcessSize { cols, rows },
                        ProcessPid(spawned.pid),
                        ProcessStartedAt(Instant::now()),
                        ProcessUpdates(update_tx),
                        ProcessRawOutput(raw_output_tx),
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
            (
                &ProcessSize,
                &ProcessInput,
                &ProcessUpdates,
                &ProcessRawOutput,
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
        (size, input, updates, raw_output),
        (mut pty, mut emulator),
        (mut selection, copy_mode, mut viewport, mut terminal_mode),
        (mut directory, mut command_status, mut run_completion, mut exit),
        keep_after_exit,
    ) in &mut processes
    {
        let pty = pty.0.get();
        let (exited, next_wake) = poll::ProcessPoller(&mut exit).poll_process(
            *size,
            (input, updates, raw_output),
            pty,
            emulator.0.get(),
            (&mut selection, copy_mode, &mut viewport, &mut terminal_mode),
            (&mut directory, &mut command_status, &mut run_completion),
        );
        if !exited {
            if let (Some(delay), Some(tx)) = (next_wake, wake_tx) {
                let now = Instant::now();
                if delay.is_zero() {
                    let _ = tx.send(());
                } else {
                    let target = now + delay;
                    let needs_schedule =
                        exit.wake_scheduled.as_ref().is_none_or(|(until, busy)| {
                            !busy.load(std::sync::atomic::Ordering::Acquire)
                                || now >= *until
                                || target < *until
                        });
                    if needs_schedule {
                        let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                        exit.wake_scheduled = Some((target, std::sync::Arc::clone(&busy)));
                        crate::driver::pty_reader::PtyReader::schedule_wake(
                            delay,
                            tx.clone(),
                            busy,
                        );
                    }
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
