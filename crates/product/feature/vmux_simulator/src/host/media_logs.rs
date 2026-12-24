use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, UiEvent, UiIpcEventPlugin};
use vmux_job::{BlockingTaskFailed, JobSet};

use super::SimulatorDevice;
use super::media_jobs::{
    BoundedCommandOutcome, CONSOLE_LOG_TIMEOUT, MAX_LOG_STDOUT_BYTES, PendingBoundedCommand,
};
use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorToggleLogsRequest,
};

pub(super) struct SimulatorMediaLogsPlugin;

impl Plugin for SimulatorMediaLogsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            SimulatorToggleLogsRequest,
            SimulatorLogsFilterRequest,
            SimulatorLogsRefreshRequest,
            SimulatorLogsClearRequest,
        )>::default())
            .add_observer(on_toggle_logs)
            .add_observer(on_logs_filter)
            .add_observer(on_logs_refresh)
            .add_observer(on_logs_clear)
            .add_systems(
                Update,
                (
                    sync_logs_query.run_if(any_with_component::<vmux_ecs::PageMetadata>),
                    fetch_initial_logs
                        .run_if(any_with_component::<SimulatorConsoleLogsState>)
                        .run_if(any_with_component::<SimulatorDevice>),
                )
                    .chain(),
            )
            .add_systems(
                Update,
                apply_logs_ui_tasks.in_set(JobSet::Apply).run_if(
                    any_with_component::<BoundedCommandOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<BoundedCommandOutcome>>),
                ),
            );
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

fn sync_logs_query(
    pages: Query<(Entity, &vmux_ecs::PageMetadata), Without<SimulatorConsoleLogsState>>,
    mut commands: Commands,
) {
    for (entity, metadata) in &pages {
        let wants_logs = metadata.url.split_once('?').is_some_and(|(_, query)| {
            query
                .split('#')
                .next()
                .unwrap_or(query)
                .split('&')
                .any(|pair| matches!(pair, "logs=1" | "logs=true"))
        });
        if !wants_logs {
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
    pages: Query<(Entity, &SimulatorConsoleLogsState), Without<InitialLogsFetched>>,
    devices: Query<(), With<SimulatorDevice>>,
    pending: Query<&PendingLogsUi>,
    mut commands: Commands,
) {
    for (entity, state) in &pages {
        let has_pending = pending.iter().any(|task| task.target == entity);
        if state.open && devices.contains(entity) && !has_pending {
            commands.entity(entity).insert(InitialLogsFetched);
            commands.trigger(UiEvent {
                page: entity,
                payload: SimulatorLogsRefreshRequest,
            });
        }
    }
}

fn on_toggle_logs(
    trigger: On<UiEvent<SimulatorToggleLogsRequest>>,
    devices: Query<&SimulatorDevice>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let device = devices.get(entity).ok();
    let filter = if let Ok(mut state) = logs.get_mut(entity) {
        state.open = !state.open;
        if !state.open {
            return;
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
        return;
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

fn on_logs_filter(
    trigger: On<UiEvent<SimulatorLogsFilterRequest>>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let query = trigger.event().payload.query.clone();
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

fn on_logs_refresh(
    trigger: On<UiEvent<SimulatorLogsRefreshRequest>>,
    devices: Query<&SimulatorDevice>,
    logs: Query<&SimulatorConsoleLogsState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let (Ok(device), Ok(state)) = (devices.get(entity), logs.get(entity)) else {
        return;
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

fn on_logs_clear(
    trigger: On<UiEvent<SimulatorLogsClearRequest>>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
) {
    if let Ok(mut state) = logs.get_mut(trigger.event_target()) {
        state.lines.clear();
    }
}

type CompletedLogsUi<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingLogsUi,
        Option<&'static BoundedCommandOutcome>,
        Option<&'static BlockingTaskFailed<BoundedCommandOutcome>>,
    ),
    Or<(
        With<BoundedCommandOutcome>,
        With<BlockingTaskFailed<BoundedCommandOutcome>>,
    )>,
>;

fn apply_logs_ui_tasks(
    tasks: CompletedLogsUi,
    devices: Query<&SimulatorDevice>,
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
