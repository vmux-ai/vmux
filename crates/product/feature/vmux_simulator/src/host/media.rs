use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{JobWake, TaskPoll, UiEvent, UiIpcEventPlugin};
use vmux_job::Job;

use super::media_jobs::{
    CaptureScreenshotJob, ReadConsoleLogsJob, ReadMediaFileJob, StartRecordingJob,
    StopRecordingJob, WriteMediaFileJob,
};
use super::media_tools::{PngVisualDiff, SimulatorMediaToolsPlugin};
pub use super::media_tools::{
    SimulatorConsoleLogsToolRequest, SimulatorRecordVideoRequest, SimulatorUiConfigToolRequest,
    SimulatorVisualDiffToolRequest,
};
use super::{Axe, SimulatorDevice};
use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorRecordToggleRequest, SimulatorSaveBaselineRequest, SimulatorToggleLogsRequest,
    SimulatorVisualDiffRequest,
};

pub(super) struct SimulatorMediaPlugin;

impl Plugin for SimulatorMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SimulatorMediaToolsPlugin,
            UiIpcEventPlugin::<(
                SimulatorRecordToggleRequest,
                SimulatorSaveBaselineRequest,
                SimulatorVisualDiffRequest,
                SimulatorToggleLogsRequest,
                SimulatorLogsFilterRequest,
                SimulatorLogsRefreshRequest,
                SimulatorLogsClearRequest,
            )>::default(),
        ))
        .add_observer(on_recording_state_added)
        .add_observer(on_record_toggle)
        .add_observer(on_save_baseline)
        .add_observer(on_visual_diff_ui)
        .add_observer(on_toggle_logs)
        .add_observer(on_logs_filter)
        .add_observer(on_logs_refresh)
        .add_observer(on_logs_clear)
        .add_systems(
            Update,
            (
                sync_logs_query,
                fetch_initial_logs,
                poll_ui_tasks,
                poll_logs_ui_tasks,
            )
                .chain(),
        );
    }
}

#[derive(Component)]
pub(super) struct SimulatorRecordingState {
    pub(super) output_path: String,
    pub(super) handle: Arc<Mutex<Option<Child>>>,
}

impl Drop for SimulatorRecordingState {
    fn drop(&mut self) {
        let job = StopRecordingJob {
            handle: Arc::clone(&self.handle),
            verify_output: None,
        };
        if let Some(pool) = IoTaskPool::try_get() {
            pool.spawn(async move {
                let _ = job.run();
            })
            .detach();
        } else {
            let _ = job.run();
        }
    }
}

enum MediaUiOutcome {
    RecordingStopped(Result<String, String>),
    BaselineSaved(Result<String, String>),
    VisualDiff(Result<(u32, String, String), String>),
}

#[derive(Component)]
struct PendingMediaUiTask {
    target: Entity,
    udid: String,
    task: Task<MediaUiOutcome>,
}

#[derive(Component)]
struct PendingLogsUiTask {
    udid: String,
    task: Task<Result<Vec<String>, String>>,
}

#[derive(Component, Default, Clone)]
pub(super) struct SimulatorVisualDiffState {
    pub(super) last_recording_path: String,
    pub(super) baseline_path: String,
    pub(super) diff_ratio_bps: Option<u32>,
    pub(super) diff_image_path: String,
    pub(super) diff_status: String,
}

#[derive(Component, Default, Clone)]
pub(super) struct SimulatorConsoleLogsState {
    pub(super) open: bool,
    pub(super) filter: String,
    pub(super) lines: Vec<String>,
}

pub(super) struct MediaPathGenerator;

impl MediaPathGenerator {
    pub(super) fn temp_file(prefix: &str, ext: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vmux-simulator-{prefix}-{}-{}.{ext}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ))
    }
}

#[derive(Component)]
struct RecordStartPending;

fn on_recording_state_added(trigger: On<Add<SimulatorRecordingState>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<RecordStartPending>();
}

fn on_record_toggle(
    trigger: On<UiEvent<SimulatorRecordToggleRequest>>,
    devices: Query<(
        &SimulatorDevice,
        Option<&SimulatorRecordingState>,
        Has<RecordStartPending>,
    )>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((device, recording, start_pending)) = devices.get(entity) else {
        return;
    };
    if let Some(active) = recording {
        commands.entity(entity).try_remove::<RecordStartPending>();
        let Some(child) = active.handle.lock().ok().and_then(|mut guard| guard.take()) else {
            return;
        };
        let handle = Arc::new(Mutex::new(Some(child)));
        let saved = active.output_path.clone();
        let udid = device.udid.clone();
        commands.entity(entity).remove::<SimulatorRecordingState>();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        commands.spawn(PendingMediaUiTask {
            target: entity,
            udid,
            task: IoTaskPool::get().spawn(async move {
                let result = StopRecordingJob {
                    handle,
                    verify_output: Some(PathBuf::from(&saved)),
                }
                .run()
                .map(|()| saved);
                if let Some(wake) = wake {
                    wake.wake();
                }
                MediaUiOutcome::RecordingStopped(result)
            }),
        });
        return;
    }
    if start_pending {
        return;
    }
    commands.entity(entity).insert(RecordStartPending);
    let path = MediaPathGenerator::temp_file("recording", "mp4");
    match (StartRecordingJob {
        udid: device.udid.clone(),
        output: path.clone(),
    })
    .run()
    {
        Ok(child) => {
            commands.entity(entity).insert(SimulatorRecordingState {
                output_path: path.to_string_lossy().into_owned(),
                handle: Arc::new(Mutex::new(Some(child))),
            });
        }
        Err(error) => {
            commands.entity(entity).try_remove::<RecordStartPending>();
            if let Ok(mut state) = diffs.get_mut(entity) {
                state.diff_ratio_bps = None;
                state.diff_status = error;
            } else {
                commands.entity(entity).insert(SimulatorVisualDiffState {
                    diff_status: error,
                    ..Default::default()
                });
            }
        }
    }
}

fn on_save_baseline(
    trigger: On<UiEvent<SimulatorSaveBaselineRequest>>,
    devices: Query<(&SimulatorDevice, &Axe)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((device, axe)) = devices.get(entity) else {
        return;
    };
    let device = device.clone();
    let axe = axe.clone();
    let udid = device.udid.clone();
    let path = MediaPathGenerator::temp_file("baseline", "png");
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    commands.spawn(PendingMediaUiTask {
        target: entity,
        udid,
        task: IoTaskPool::get().spawn(async move {
            let result = CaptureScreenshotJob {
                axe: axe.path,
                udid: device.udid,
                path: path.clone(),
            }
            .run()
            .map(|_| path.to_string_lossy().into_owned());
            if let Some(wake) = wake {
                wake.wake();
            }
            MediaUiOutcome::BaselineSaved(result)
        }),
    });
}

fn on_visual_diff_ui(
    trigger: On<UiEvent<SimulatorVisualDiffRequest>>,
    devices: Query<(&SimulatorDevice, &Axe)>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let (Ok((device, axe)), Ok(mut state)) = (devices.get(entity), diffs.get_mut(entity)) else {
        return;
    };
    if state.baseline_path.is_empty() {
        state.diff_ratio_bps = None;
        state.diff_status = "Capture a baseline first".to_string();
        return;
    }
    let baseline_path = PathBuf::from(&state.baseline_path);
    let device = device.clone();
    let axe = axe.clone();
    let udid = device.udid.clone();
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    commands.spawn(PendingMediaUiTask {
        target: entity,
        udid,
        task: IoTaskPool::get().spawn(async move {
            let result = (|| {
                let baseline_bytes = ReadMediaFileJob {
                    path: baseline_path,
                }
                .run()?;
                let current_path = MediaPathGenerator::temp_file("current", "png");
                let current_bytes = CaptureScreenshotJob {
                    axe: axe.path,
                    udid: device.udid,
                    path: current_path.clone(),
                }
                .run();
                let _ = std::fs::remove_file(&current_path);
                let current_bytes = current_bytes?;
                let outcome = PngVisualDiff {
                    baseline: &baseline_bytes,
                    current: &current_bytes,
                    channel_threshold: 4,
                }
                .compare()?;
                let diff_path = MediaPathGenerator::temp_file("diff", "png");
                WriteMediaFileJob {
                    path: diff_path.clone(),
                    bytes: outcome.diff_png,
                }
                .run()?;
                let status = format!(
                    "{:.2}% changed ({}/{})",
                    f64::from(outcome.diff_ratio_bps) / 100.0,
                    outcome.mismatched_pixels,
                    outcome.total_pixels
                );
                Ok((
                    outcome.diff_ratio_bps,
                    diff_path.to_string_lossy().into_owned(),
                    status,
                ))
            })();
            if let Some(wake) = wake {
                wake.wake();
            }
            MediaUiOutcome::VisualDiff(result)
        }),
    });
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
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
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
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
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

fn poll_ui_tasks(
    mut tasks: Query<(Entity, &mut PendingMediaUiTask)>,
    devices: Query<&SimulatorDevice>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (task_entity, mut pending) in &mut tasks {
        let Some(outcome) = poll.poll(&mut pending.task) else {
            continue;
        };
        commands.entity(task_entity).despawn();
        let target = pending.target;
        if devices
            .get(target)
            .ok()
            .is_none_or(|device| device.udid != pending.udid)
        {
            continue;
        }
        let apply = |state: &mut SimulatorVisualDiffState, outcome: MediaUiOutcome| match outcome {
            MediaUiOutcome::RecordingStopped(Ok(saved)) => {
                state.last_recording_path = saved;
            }
            MediaUiOutcome::RecordingStopped(Err(error))
            | MediaUiOutcome::BaselineSaved(Err(error))
            | MediaUiOutcome::VisualDiff(Err(error)) => {
                state.diff_ratio_bps = None;
                state.diff_status = error;
            }
            MediaUiOutcome::BaselineSaved(Ok(path)) => {
                state.baseline_path = path;
                state.diff_ratio_bps = None;
                state.diff_image_path.clear();
                state.diff_status = "Baseline saved".to_string();
            }
            MediaUiOutcome::VisualDiff(Ok((bps, diff_image_path, status))) => {
                state.diff_ratio_bps = Some(bps);
                state.diff_image_path = diff_image_path;
                state.diff_status = status;
            }
        };
        if let Ok(mut state) = diffs.get_mut(target) {
            apply(&mut state, outcome);
        } else {
            let mut state = SimulatorVisualDiffState::default();
            apply(&mut state, outcome);
            commands.entity(target).insert(state);
        }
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

#[cfg(test)]
mod tests {
    use super::super::SimulatorControlResponse;
    use super::*;
    use vmux_api::BinEvent;

    #[test]
    fn logs_ui_events_toggle_filter_and_clear_state() {
        let mut app = App::new();
        app.add_message::<SimulatorControlResponse>()
            .add_plugins(SimulatorMediaPlugin);
        let entity = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: SimulatorToggleLogsRequest,
        });
        app.update();
        assert!(
            app.world()
                .get::<SimulatorConsoleLogsState>(entity)
                .unwrap()
                .open
        );
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: SimulatorLogsFilterRequest {
                query: "AutoLayout".to_string(),
            },
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<SimulatorConsoleLogsState>(entity)
                .unwrap()
                .filter,
            "AutoLayout"
        );
        app.world_mut()
            .get_mut::<SimulatorConsoleLogsState>(entity)
            .unwrap()
            .lines
            .push("warning: layout".to_string());
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: SimulatorLogsClearRequest,
        });
        app.update();
        assert!(
            app.world()
                .get::<SimulatorConsoleLogsState>(entity)
                .unwrap()
                .lines
                .is_empty()
        );
    }

    #[test]
    fn media_plugin_registers_all_ui_ipc_events() {
        let mut app = App::new();
        app.add_message::<SimulatorControlResponse>()
            .add_plugins((vmux_ecs::UiIpcPlugin, SimulatorMediaPlugin));
        let page = app
            .world_mut()
            .spawn((
                vmux_ecs::UiIpcGeneration(1),
                vmux_ecs::UiIpcNavigationRevision(1),
                vmux_ecs::UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(vmux_api::page::UiEventPermissions {
            url: "vmux://simulator/",
            owns_subtree: true,
            permissions: &[
                SimulatorRecordToggleRequest::PERMISSION,
                SimulatorSaveBaselineRequest::PERMISSION,
                SimulatorVisualDiffRequest::PERMISSION,
                SimulatorToggleLogsRequest::PERMISSION,
                SimulatorLogsFilterRequest::PERMISSION,
                SimulatorLogsRefreshRequest::PERMISSION,
                SimulatorLogsClearRequest::PERMISSION,
            ],
        });
        app.world_mut()
            .write_message(vmux_ecs::UiReceiveRaw::from_event(
                page,
                "vmux://simulator/",
                (1, 1, 1),
                &SimulatorToggleLogsRequest,
            ));
        app.world_mut()
            .write_message(vmux_ecs::UiReceiveRaw::from_event(
                page,
                "vmux://simulator/",
                (1, 1, 1),
                &SimulatorLogsFilterRequest {
                    query: "ipc".to_string(),
                },
            ));
        app.update();
        let state = app.world().get::<SimulatorConsoleLogsState>(page).unwrap();
        assert!(state.open);
        assert_eq!(state.filter, "ipc");
    }
}
