use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use tokio::sync::broadcast;
use vmux_api::ProcessId;
use vmux_ecs::{TokioRuntime, TokioRuntimePlugin};

use inspect::InspectPlugin;
use interact::InteractPlugin;

use crate::emulator::{ProcessEmulator, TerminalEmulator};
use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::platform::{DrainedPtyReader, KilledPty, PtyReaderDrainRequest, ScheduledWake};
use crate::pty::{ProcessPty, PtyInputWriter, SpawnedPty};
use crate::run_marker::RunMarker;
use crate::runtime::{self, ProcessCreated, ProcessRuntimeError, ProcessWake, RuntimeInbox};
use crate::selection::{ProcessCopyMode, ProcessSelection};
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
        app.world_mut()
            .get_resource_or_insert_with(|| ProcessEnvConfig::from(CurrentProcessEnv));
        app.add_plugins((TokioRuntimePlugin::default(), InteractPlugin, InspectPlugin))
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
            .add_systems(vmux_ecs::ShutdownComplete, finish_shutdown);
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProcessShell(String);

#[derive(Component, Clone)]
struct ProcessDirectory(String);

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
    runtime: Res<TokioRuntime>,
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
            Err(ProcessRuntimeError::AlreadyExists(launch.id))
        } else {
            SpawnedPty::spawn(
                &runtime.handle,
                crate::pty::PtySpawnSpec {
                    command: &launch.command,
                    args: launch.args,
                    cwd: &launch.cwd,
                    env: launch.env,
                    cols,
                    rows,
                },
                wake.0.clone(),
                delay,
            )
            .map_err(ProcessRuntimeError::SpawnFailed)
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
            if let Some(code) = KilledPty::from(pty.0.get()).0 {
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
            let _ = KilledPty::from(pty.0.get());
            commands.entity(entity).despawn();
        }
        let _ = request.reply.send(());
    }
}

fn finish_shutdown(mut processes: Populated<(Entity, &mut ProcessPty)>, mut commands: Commands) {
    for (entity, mut pty) in &mut processes {
        let _ = KilledPty::from(pty.0.get());
        commands.entity(entity).despawn();
    }
}

fn poll(
    mut poll: poll::ProcessPoll,
    wakes: Query<&ProcessWake>,
    runtime: Res<TokioRuntime>,
    mut commands: Commands,
) {
    let wake_tx = wakes.iter().next().map(|wake| &wake.0);
    let active: Vec<Entity> = poll
        .processes
        .iter()
        .filter(|process| process.exited.is_none())
        .map(|process| process.entity)
        .collect();
    for entity in active {
        let Some((exited, next_wake)) = poll.poll_entity(entity) else {
            continue;
        };
        let Ok(mut process) = poll.processes.get_mut(entity) else {
            continue;
        };
        if !exited {
            if let (Some(delay), Some(tx)) = (next_wake, wake_tx) {
                let now = Instant::now();
                if delay.is_zero() {
                    let _ = tx.send(());
                } else {
                    let target = now + delay;
                    let needs_schedule =
                        process
                            .exit
                            .wake_scheduled
                            .as_ref()
                            .is_none_or(|(until, busy)| {
                                !busy.load(std::sync::atomic::Ordering::Acquire)
                                    || now >= *until
                                    || target < *until
                            });
                    if needs_schedule {
                        let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                        process.exit.wake_scheduled = Some((target, std::sync::Arc::clone(&busy)));
                        let _ = ScheduledWake::from((&runtime.handle, delay, tx.clone(), busy));
                    }
                }
            }
            continue;
        }
        let pty = process.pty.0.get();
        if process.keep_after_exit.is_some() {
            let _ = DrainedPtyReader::from(PtyReaderDrainRequest {
                state: &mut pty.reader_state,
                pty_rx: &mut pty.pty_rx,
                master: &mut pty.master,
                reader_thread: pty.reader_thread.take(),
            });
            commands.entity(entity).remove::<Running>().insert(Exited);
            continue;
        }
        let _ = KilledPty::from(pty);
        commands.entity(entity).despawn();
    }
}
