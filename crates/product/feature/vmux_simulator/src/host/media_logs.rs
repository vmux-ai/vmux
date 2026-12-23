use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{JobWake, TaskPoll, UiEvent, UiIpcEventPlugin};
use vmux_job::Job;

use super::SimulatorDevice;
use super::media_jobs::ReadConsoleLogsJob;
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
                    poll_logs_ui_tasks.run_if(any_with_component::<PendingLogsUiTask>),
                )
                    .chain(),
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
struct PendingLogsUiTask {
    udid: String,
    task: Task<Result<Vec<String>, String>>,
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
    pending: Query<(), With<PendingLogsUiTask>>,
    mut commands: Commands,
) {
    for (entity, state) in &pages {
        if state.open && devices.contains(entity) && !pending.contains(entity) {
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
    let udid = device.udid.clone();
    let task_udid = udid.clone();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    commands.entity(entity).insert(PendingLogsUiTask {
        udid,
        task: IoTaskPool::get().spawn(async move {
            let result = ReadConsoleLogsJob {
                udid: task_udid,
                seconds: 20,
                filter,
                limit: 120,
            }
            .run();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }),
    });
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
    let udid = device.udid.clone();
    let task_udid = udid.clone();
    let filter = state.filter.clone();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    commands.entity(entity).insert(PendingLogsUiTask {
        udid,
        task: IoTaskPool::get().spawn(async move {
            let result = ReadConsoleLogsJob {
                udid: task_udid,
                seconds: 30,
                filter: Some(filter),
                limit: 150,
            }
            .run();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }),
    });
}

fn on_logs_clear(
    trigger: On<UiEvent<SimulatorLogsClearRequest>>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
) {
    if let Ok(mut state) = logs.get_mut(trigger.event_target()) {
        state.lines.clear();
    }
}

fn poll_logs_ui_tasks(
    mut tasks: Query<(Entity, Option<&SimulatorDevice>, &mut PendingLogsUiTask)>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, device, mut pending) in &mut tasks {
        let Some(result) = poll.poll(&mut pending.task) else {
            continue;
        };
        commands.entity(entity).remove::<PendingLogsUiTask>();
        if device.is_none_or(|device| device.udid != pending.udid) {
            continue;
        }
        if let Ok(mut state) = logs.get_mut(entity) {
            match result {
                Ok(lines) => state.lines = lines,
                Err(error) => state.lines = vec![error],
            }
        }
    }
}
