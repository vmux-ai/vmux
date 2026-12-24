use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::time::Clock;
use vmux_ecs::{JobWake, OperationBundle, UiEvent, UiIpcEventPlugin};
use vmux_job::{BlockingTaskFailed, JobSet};

use super::media_jobs::{
    PendingScreenshot, PendingStopRecording, PendingVisualDiff, ScreenshotOutcome,
    SimulatorMediaJobsPlugin, StopRecordingOutcome, VisualDiffTaskOutcome,
};
pub(super) use super::media_logs::SimulatorConsoleLogsState;
use super::media_logs::SimulatorMediaLogsPlugin;
use super::media_tools::SimulatorMediaToolsPlugin;
pub use super::media_tools::{
    SimulatorConsoleLogsToolRequest, SimulatorRecordVideoRequest, SimulatorUiConfigToolRequest,
    SimulatorVisualDiffToolRequest,
};
use super::{Axe, SimulatorDevice};
use crate::event::{
    SimulatorRecordToggleRequest, SimulatorSaveBaselineRequest, SimulatorVisualDiffRequest,
};
use crate::platform::{Host, SimulatorPlatform};

pub(super) struct SimulatorMediaPlugin;

impl Plugin for SimulatorMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SimulatorMediaJobsPlugin,
            SimulatorMediaLogsPlugin,
            SimulatorMediaToolsPlugin,
            UiIpcEventPlugin::<(
                SimulatorRecordToggleRequest,
                SimulatorSaveBaselineRequest,
                SimulatorVisualDiffRequest,
            )>::default(),
        ))
        .add_observer(on_recording_state_added)
        .add_observer(on_record_toggle)
        .add_observer(on_save_baseline)
        .add_observer(on_visual_diff_ui)
        .add_systems(
            Update,
            (
                apply_stop_recording_ui.run_if(
                    any_with_component::<StopRecordingOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<StopRecordingOutcome>>),
                ),
                apply_save_baseline_ui.run_if(
                    any_with_component::<ScreenshotOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<ScreenshotOutcome>>),
                ),
                apply_visual_diff_ui.run_if(
                    any_with_component::<VisualDiffTaskOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<VisualDiffTaskOutcome>>),
                ),
            )
                .in_set(JobSet::Apply),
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
        let Some(mut child) = self.handle.lock().ok().and_then(|mut guard| guard.take()) else {
            return;
        };
        let mut stop = move || {
            Host::interrupt_child(&child);
            let deadline = Clock::real().now() + Duration::from_secs(5);
            let mut stopped = false;
            while Clock::real().now() < deadline {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        stopped = true;
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                    Err(_) => return,
                }
            }
            if !stopped {
                let _ = child.kill();
                let _ = child.wait();
            }
        };
        if let Some(pool) = IoTaskPool::try_get() {
            pool.spawn(async move {
                stop();
            })
            .detach();
        } else {
            stop();
        }
    }
}

#[derive(Component)]
struct MediaUiTarget {
    target: Entity,
    udid: String,
}

#[derive(Component)]
struct MediaUiSavedPath(String);

#[derive(Component, Default, Clone)]
pub(super) struct SimulatorVisualDiffState {
    pub(super) last_recording_path: String,
    pub(super) baseline_path: String,
    pub(super) diff_ratio_bps: Option<u32>,
    pub(super) diff_image_path: String,
    pub(super) diff_status: String,
}

pub(super) struct TempMediaPath(pub(super) &'static str, pub(super) &'static str);

impl From<TempMediaPath> for PathBuf {
    fn from(spec: TempMediaPath) -> Self {
        std::env::temp_dir().join(format!(
            "vmux-simulator-{}-{}-{}.{}",
            spec.0,
            std::process::id(),
            uuid::Uuid::new_v4().simple(),
            spec.1,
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
        commands.spawn((
            OperationBundle::named("simulator-stop-recording-ui"),
            MediaUiTarget {
                target: entity,
                udid,
            },
            MediaUiSavedPath(saved.clone()),
            PendingStopRecording {
                handle,
                verify_output: Some(PathBuf::from(&saved)),
            },
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
        return;
    }
    if start_pending {
        return;
    }
    commands.entity(entity).insert(RecordStartPending);
    let path = PathBuf::from(TempMediaPath("recording", "mp4"));
    let raw = path.to_string_lossy();
    let started = if raw.is_empty() || raw.starts_with('-') {
        Err("invalid simulator recording output path".to_string())
    } else if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        Err(format!("could not create recording directory: {error}"))
    } else {
        Command::new("xcrun")
            .args([
                "simctl",
                "io",
                &device.udid,
                "recordVideo",
                "--codec=h264",
                "--force",
                "--",
            ])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start simulator video recording: {error}"))
    };
    match started {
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
    let path = PathBuf::from(TempMediaPath("baseline", "png"));
    commands.spawn((
        OperationBundle::named("simulator-save-baseline-ui"),
        MediaUiTarget {
            target: entity,
            udid: device.udid.clone(),
        },
        MediaUiSavedPath(path.to_string_lossy().into_owned()),
        PendingScreenshot {
            axe: axe.path.clone(),
            udid: device.udid.clone(),
            path,
        },
    ));
    if let Some(wake) = wake.as_ref() {
        wake.0.wake_by_ref();
    }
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
    commands.spawn((
        OperationBundle::named("simulator-visual-diff-ui"),
        MediaUiTarget {
            target: entity,
            udid: device.udid.clone(),
        },
        PendingVisualDiff {
            baseline_path,
            current_path: None,
            capture: Some((axe.path.clone(), device.udid.clone())),
            diff_output: None,
        },
    ));
    if let Some(wake) = wake.as_ref() {
        wake.0.wake_by_ref();
    }
}

type CompletedStopRecordingUi<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MediaUiTarget,
        &'static MediaUiSavedPath,
        Option<&'static StopRecordingOutcome>,
        Option<&'static BlockingTaskFailed<StopRecordingOutcome>>,
    ),
    Or<(
        With<StopRecordingOutcome>,
        With<BlockingTaskFailed<StopRecordingOutcome>>,
    )>,
>;

type CompletedSaveBaselineUi<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MediaUiTarget,
        &'static MediaUiSavedPath,
        Option<&'static ScreenshotOutcome>,
        Option<&'static BlockingTaskFailed<ScreenshotOutcome>>,
    ),
    Or<(
        With<ScreenshotOutcome>,
        With<BlockingTaskFailed<ScreenshotOutcome>>,
    )>,
>;

type CompletedVisualDiffUi<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MediaUiTarget,
        Option<&'static VisualDiffTaskOutcome>,
        Option<&'static BlockingTaskFailed<VisualDiffTaskOutcome>>,
    ),
    Or<(
        With<VisualDiffTaskOutcome>,
        With<BlockingTaskFailed<VisualDiffTaskOutcome>>,
    )>,
>;

fn apply_stop_recording_ui(
    tasks: CompletedStopRecordingUi,
    devices: Query<&SimulatorDevice>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    mut commands: Commands,
) {
    for (task_entity, target, saved, outcome, failed) in &tasks {
        commands.entity(task_entity).despawn();
        if devices
            .get(target.target)
            .ok()
            .is_none_or(|device| device.udid != target.udid)
        {
            continue;
        }
        let result = match (outcome, failed) {
            (Some(StopRecordingOutcome(Ok(()))), _) => Ok(saved.0.clone()),
            (Some(StopRecordingOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut state) = diffs.get_mut(target.target) {
            match result {
                Ok(path) => state.last_recording_path = path,
                Err(error) => {
                    state.diff_ratio_bps = None;
                    state.diff_status = error;
                }
            }
        } else {
            let mut state = SimulatorVisualDiffState::default();
            match result {
                Ok(path) => state.last_recording_path = path,
                Err(error) => state.diff_status = error,
            }
            commands.entity(target.target).insert(state);
        }
    }
}

fn apply_save_baseline_ui(
    tasks: CompletedSaveBaselineUi,
    devices: Query<&SimulatorDevice>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    mut commands: Commands,
) {
    for (task_entity, target, saved, outcome, failed) in &tasks {
        commands.entity(task_entity).despawn();
        if devices
            .get(target.target)
            .ok()
            .is_none_or(|device| device.udid != target.udid)
        {
            continue;
        }
        let result = match (outcome, failed) {
            (Some(ScreenshotOutcome(Ok(_))), _) => Ok(saved.0.clone()),
            (Some(ScreenshotOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut state) = diffs.get_mut(target.target) {
            match result {
                Ok(path) => {
                    state.baseline_path = path;
                    state.diff_ratio_bps = None;
                    state.diff_image_path.clear();
                    state.diff_status = "Baseline saved".to_string();
                }
                Err(error) => {
                    state.diff_ratio_bps = None;
                    state.diff_status = error;
                }
            }
        } else {
            let mut state = SimulatorVisualDiffState::default();
            match result {
                Ok(path) => {
                    state.baseline_path = path;
                    state.diff_status = "Baseline saved".to_string();
                }
                Err(error) => state.diff_status = error,
            }
            commands.entity(target.target).insert(state);
        }
    }
}

fn apply_visual_diff_ui(
    tasks: CompletedVisualDiffUi,
    devices: Query<&SimulatorDevice>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    mut commands: Commands,
) {
    for (task_entity, target, outcome, failed) in &tasks {
        commands.entity(task_entity).despawn();
        if devices
            .get(target.target)
            .ok()
            .is_none_or(|device| device.udid != target.udid)
        {
            continue;
        }
        let result = match (outcome, failed) {
            (Some(VisualDiffTaskOutcome(Ok(saved))), _) => {
                let status = format!(
                    "{:.2}% changed ({}/{})",
                    f64::from(saved.diff_ratio_bps) / 100.0,
                    saved.mismatched_pixels,
                    saved.total_pixels
                );
                Ok((
                    saved.diff_ratio_bps,
                    saved.diff_path.to_string_lossy().into_owned(),
                    status,
                ))
            }
            (Some(VisualDiffTaskOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut state) = diffs.get_mut(target.target) {
            match result {
                Ok((bps, diff_image_path, status)) => {
                    state.diff_ratio_bps = Some(bps);
                    state.diff_image_path = diff_image_path;
                    state.diff_status = status;
                }
                Err(error) => {
                    state.diff_ratio_bps = None;
                    state.diff_status = error;
                }
            }
        } else {
            let mut state = SimulatorVisualDiffState::default();
            match result {
                Ok((bps, diff_image_path, status)) => {
                    state.diff_ratio_bps = Some(bps);
                    state.diff_image_path = diff_image_path;
                    state.diff_status = status;
                }
                Err(error) => state.diff_status = error,
            }
            commands.entity(target.target).insert(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::SimulatorControlResponse;
    use super::*;
    use crate::event::{
        SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
        SimulatorToggleLogsRequest,
    };
    use vmux_api::BinEvent;

    #[test]
    fn logs_ui_events_toggle_filter_and_clear_state() {
        let mut app = App::new();
        app.add_message::<SimulatorControlResponse>().add_plugins((
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            SimulatorMediaPlugin,
        ));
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
        app.add_message::<SimulatorControlResponse>().add_plugins((
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiIpcPlugin,
            SimulatorMediaPlugin,
        ));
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
