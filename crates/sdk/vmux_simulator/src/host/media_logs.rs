use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{FrameSet, JobWake, OperationBundle};
use vmux_job::{JobSet, WorkerTaskFailed};

use super::Device;
use super::media_jobs::{
    BoundedCommandOutcome, CONSOLE_LOG_TIMEOUT, MAX_LOG_STDOUT_BYTES, PendingBoundedCommand,
};
use crate::{LogsClearRequest, LogsFilterRequest, LogsRefreshRequest, Session, ToggleLogsRequest};

pub(super) struct SimulatorMediaLogsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LogsCommandPhase {
    Prepare,
    Mutate,
}

impl Plugin for SimulatorMediaLogsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ToggleLogsRequest>()
            .add_message::<LogsFilterRequest>()
            .add_message::<LogsRefreshRequest>()
            .add_message::<LogsClearRequest>()
            .configure_sets(
                Update,
                (LogsCommandPhase::Prepare, LogsCommandPhase::Mutate)
                    .chain()
                    .in_set(FrameSet::Command),
            )
            .add_systems(
                Update,
                (
                    sync_logs_session,
                    fetch_initial_logs,
                    toggle_logs.run_if(on_message::<ToggleLogsRequest>),
                    ApplyDeferred,
                )
                    .chain()
                    .in_set(LogsCommandPhase::Prepare),
            )
            .add_systems(
                Update,
                (
                    update_logs_filter.run_if(on_message::<LogsFilterRequest>),
                    refresh_logs.run_if(on_message::<LogsRefreshRequest>),
                    clear_logs.run_if(on_message::<LogsClearRequest>),
                )
                    .chain()
                    .in_set(LogsCommandPhase::Mutate),
            )
            .add_systems(Update, apply_logs_ui_tasks.in_set(JobSet::Apply));
    }
}

#[derive(Component, Default, Clone)]
pub(super) struct SimulatorConsoleLogsState {
    pub(super) open: bool,
    pub(super) filter: String,
    pub(super) lines: Vec<String>,
}

#[derive(Component)]
struct PendingLogsUi {
    target: Entity,
    udid: String,
    filter: Option<String>,
    limit: usize,
}

#[derive(Component)]
struct InitialLogsFetched;

fn sync_logs_session(
    sessions: Populated<(Entity, &Session), (Changed<Session>, Without<SimulatorConsoleLogsState>)>,
    mut commands: Commands,
) {
    for (entity, session) in &sessions {
        if !session.open_logs {
            continue;
        }
        commands.entity(entity).insert(SimulatorConsoleLogsState {
            open: true,
            filter: String::new(),
            lines: Vec::new(),
        });
    }
}

fn fetch_initial_logs(
    pages: Populated<(Entity, &SimulatorConsoleLogsState), Without<InitialLogsFetched>>,
    devices: Populated<(), With<Device>>,
    pending: Query<&PendingLogsUi>,
    mut refresh: MessageWriter<LogsRefreshRequest>,
    mut commands: Commands,
) {
    for (entity, state) in &pages {
        let has_pending = pending.iter().any(|task| task.target == entity);
        if state.open && devices.contains(entity) && !has_pending {
            commands.entity(entity).insert(InitialLogsFetched);
            refresh.write(LogsRefreshRequest { target: entity });
        }
    }
}

fn toggle_logs(
    mut requests: MessageReader<ToggleLogsRequest>,
    devices: Query<&Device>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let entity = request.target;
        let device = devices.get(entity).ok();
        let filter = if let Ok(mut state) = logs.get_mut(entity) {
            state.open = !state.open;
            if !state.open {
                continue;
            }
            Some(state.filter.clone())
        } else {
            commands.entity(entity).insert(SimulatorConsoleLogsState {
                open: true,
                filter: String::new(),
                lines: Vec::new(),
            });
            None
        };
        let Some(device) = device else {
            continue;
        };
        commands.spawn((
            OperationBundle::named("simulator-console-logs-ui"),
            PendingLogsUi {
                target: entity,
                udid: device.udid.clone(),
                filter,
                limit: 120,
            },
            PendingBoundedCommand {
                program: "xcrun".to_string(),
                args: vec![
                    "simctl".to_string(),
                    "spawn".to_string(),
                    device.udid.clone(),
                    "log".to_string(),
                    "show".to_string(),
                    "--last".to_string(),
                    "20s".to_string(),
                    "--style".to_string(),
                    "compact".to_string(),
                ],
                timeout: CONSOLE_LOG_TIMEOUT,
                max_stdout: MAX_LOG_STDOUT_BYTES,
            },
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
    }
}

fn update_logs_filter(
    mut requests: MessageReader<LogsFilterRequest>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let entity = request.target;
        let query = request.query.clone();
        if let Ok(mut state) = logs.get_mut(entity) {
            state.filter = query;
        } else {
            commands.entity(entity).insert(SimulatorConsoleLogsState {
                open: true,
                filter: query,
                lines: Vec::new(),
            });
        }
    }
}

fn refresh_logs(
    mut requests: MessageReader<LogsRefreshRequest>,
    devices: Query<&Device>,
    logs: Query<&SimulatorConsoleLogsState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let entity = request.target;
        let (Ok(device), Ok(state)) = (devices.get(entity), logs.get(entity)) else {
            continue;
        };
        commands.spawn((
            OperationBundle::named("simulator-console-logs-ui"),
            PendingLogsUi {
                target: entity,
                udid: device.udid.clone(),
                filter: Some(state.filter.clone()),
                limit: 150,
            },
            PendingBoundedCommand {
                program: "xcrun".to_string(),
                args: vec![
                    "simctl".to_string(),
                    "spawn".to_string(),
                    device.udid.clone(),
                    "log".to_string(),
                    "show".to_string(),
                    "--last".to_string(),
                    "30s".to_string(),
                    "--style".to_string(),
                    "compact".to_string(),
                ],
                timeout: CONSOLE_LOG_TIMEOUT,
                max_stdout: MAX_LOG_STDOUT_BYTES,
            },
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
    }
}

fn clear_logs(
    mut requests: MessageReader<LogsClearRequest>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
) {
    for request in requests.read() {
        if let Ok(mut state) = logs.get_mut(request.target) {
            state.lines.clear();
        }
    }
}

fn apply_logs_ui_tasks(
    tasks: Populated<
        (
            Entity,
            &PendingLogsUi,
            Option<&BoundedCommandOutcome>,
            Option<&WorkerTaskFailed<BoundedCommandOutcome>>,
        ),
        Or<(
            With<BoundedCommandOutcome>,
            With<WorkerTaskFailed<BoundedCommandOutcome>>,
        )>,
    >,
    devices: Query<&Device>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    mut commands: Commands,
) {
    for (task_entity, pending, outcome, failed) in &tasks {
        commands.entity(task_entity).despawn();
        if devices
            .get(pending.target)
            .ok()
            .is_none_or(|device| device.udid != pending.udid)
        {
            continue;
        }
        let Ok(mut state) = logs.get_mut(pending.target) else {
            continue;
        };
        let result = match (outcome, failed) {
            (Some(BoundedCommandOutcome(Ok((stdout, stderr, ok)))), _) => {
                if !ok {
                    Err(format!(
                        "simulator console logs failed: {}",
                        String::from_utf8_lossy(stderr).trim()
                    ))
                } else {
                    let needle = pending
                        .filter
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_ascii_lowercase);
                    let mut lines: Vec<String> = String::from_utf8_lossy(stdout)
                        .lines()
                        .filter(|line| !line.trim().is_empty())
                        .filter(|line| {
                            needle
                                .as_deref()
                                .is_none_or(|query| line.to_ascii_lowercase().contains(query))
                        })
                        .map(str::to_owned)
                        .collect();
                    let cap = pending.limit.clamp(1, 500);
                    if lines.len() > cap {
                        let drain = lines.len() - cap;
                        lines.drain(..drain);
                    }
                    Ok(lines)
                }
            }
            (Some(BoundedCommandOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match result {
            Ok(lines) => state.lines = lines,
            Err(error) => state.lines = vec![error],
        }
    }
}
