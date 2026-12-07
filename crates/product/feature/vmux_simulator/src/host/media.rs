use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use vmux_ecs::UiEvent;

use super::media_tools::{
    PngVisualDiff, handle_console_logs_tool, handle_record_tool, handle_ui_config_tool,
    handle_visual_diff_tool,
};
pub use super::media_tools::{
    SimulatorConsoleLogsToolRequest, SimulatorRecordVideoRequest, SimulatorUiConfigToolRequest,
    SimulatorVisualDiffToolRequest,
};
use super::{Axe, SimulatorDevice, SimulatorDeviceOps};
use crate::driver::media::SimulatorMediaDriver;
use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorRecordToggleRequest, SimulatorSaveBaselineRequest, SimulatorToggleLogsRequest,
    SimulatorVisualDiffRequest,
};

pub(super) struct SimulatorMediaPlugin;

impl Plugin for SimulatorMediaPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SimulatorRecordVideoRequest>()
            .add_message::<SimulatorVisualDiffToolRequest>()
            .add_message::<SimulatorConsoleLogsToolRequest>()
            .add_message::<SimulatorUiConfigToolRequest>()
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
                    handle_record_tool,
                    handle_visual_diff_tool,
                    handle_console_logs_tool,
                    handle_ui_config_tool,
                ),
            );
    }
}

#[derive(Component)]
pub(super) struct SimulatorRecordingState {
    pub(super) output_path: String,
    pub(super) handle: Arc<Mutex<Option<Child>>>,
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

fn on_record_toggle(
    trigger: On<UiEvent<SimulatorRecordToggleRequest>>,
    devices: Query<(&SimulatorDevice, Option<&SimulatorRecordingState>)>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((device, recording)) = devices.get(entity) else {
        return;
    };
    if let Some(active) = recording {
        if let Ok(mut guard) = active.handle.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = SimulatorMediaDriver::stop_recording(&mut child);
        }
        let saved = active.output_path.clone();
        commands.entity(entity).remove::<SimulatorRecordingState>();
        if let Ok(mut state) = diffs.get_mut(entity) {
            state.last_recording_path = saved;
        } else {
            commands.entity(entity).insert(SimulatorVisualDiffState {
                last_recording_path: saved,
                ..Default::default()
            });
        }
        return;
    }
    let path = MediaPathGenerator::temp_file("recording", "mp4");
    match SimulatorMediaDriver::start_recording(&device.udid, &path) {
        Ok(child) => {
            commands.entity(entity).insert(SimulatorRecordingState {
                output_path: path.to_string_lossy().into_owned(),
                handle: Arc::new(Mutex::new(Some(child))),
            });
        }
        Err(error) => {
            if let Ok(mut state) = diffs.get_mut(entity) {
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
    mut diffs: Query<&mut SimulatorVisualDiffState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((device, axe)) = devices.get(entity) else {
        return;
    };
    let path = MediaPathGenerator::temp_file("baseline", "png");
    let update = match SimulatorDeviceOps(device).screenshot(axe, &path) {
        Ok(_) => (
            path.to_string_lossy().into_owned(),
            "Baseline saved".to_string(),
        ),
        Err(error) => (String::new(), error),
    };
    if let Ok(mut state) = diffs.get_mut(entity) {
        if !update.0.is_empty() {
            state.baseline_path = update.0;
            state.diff_ratio_bps = None;
            state.diff_image_path.clear();
        }
        state.diff_status = update.1;
    } else {
        commands.entity(entity).insert(SimulatorVisualDiffState {
            baseline_path: update.0,
            diff_status: update.1,
            ..Default::default()
        });
    }
}

fn on_visual_diff_ui(
    trigger: On<UiEvent<SimulatorVisualDiffRequest>>,
    devices: Query<(&SimulatorDevice, &Axe)>,
    mut diffs: Query<&mut SimulatorVisualDiffState>,
) {
    let entity = trigger.event_target();
    let (Ok((device, axe)), Ok(mut state)) = (devices.get(entity), diffs.get_mut(entity)) else {
        return;
    };
    if state.baseline_path.is_empty() {
        state.diff_status = "Capture a baseline first".to_string();
        return;
    }
    let current_path = MediaPathGenerator::temp_file("current", "png");
    let diff_path = MediaPathGenerator::temp_file("diff", "png");
    let baseline_bytes =
        match SimulatorMediaDriver::read_bytes(&PathBuf::from(&state.baseline_path)) {
            Ok(bytes) => bytes,
            Err(error) => {
                state.diff_status = error;
                return;
            }
        };
    let current_bytes = match SimulatorDeviceOps(device).screenshot(axe, &current_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            state.diff_status = error;
            return;
        }
    };
    match (PngVisualDiff {
        baseline: &baseline_bytes,
        current: &current_bytes,
        channel_threshold: 4,
    })
    .compare()
    {
        Ok(outcome) => {
            if let Err(error) = SimulatorMediaDriver::write_bytes(&diff_path, &outcome.diff_png) {
                state.diff_status = error;
                return;
            }
            state.diff_ratio_bps = Some(outcome.diff_ratio_bps);
            state.diff_image_path = diff_path.to_string_lossy().into_owned();
            state.diff_status = format!(
                "{:.2}% changed ({}/{})",
                f64::from(outcome.diff_ratio_bps) / 100.0,
                outcome.mismatched_pixels,
                outcome.total_pixels
            );
        }
        Err(error) => {
            state.diff_status = error;
        }
    }
}

fn on_toggle_logs(
    trigger: On<UiEvent<SimulatorToggleLogsRequest>>,
    devices: Query<&SimulatorDevice>,
    mut logs: Query<&mut SimulatorConsoleLogsState>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let device = devices.get(entity).ok();
    if let Ok(mut state) = logs.get_mut(entity) {
        state.open = !state.open;
        if state.open
            && let Some(device) = device
            && let Ok(lines) =
                SimulatorMediaDriver::read_console_logs(&device.udid, 20, Some(&state.filter), 120)
        {
            state.lines = lines;
        }
        return;
    }
    let lines = device
        .and_then(|device| {
            SimulatorMediaDriver::read_console_logs(&device.udid, 20, None, 120).ok()
        })
        .unwrap_or_default();
    commands.entity(entity).insert(SimulatorConsoleLogsState {
        open: true,
        filter: String::new(),
        lines,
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
    mut logs: Query<&mut SimulatorConsoleLogsState>,
) {
    let entity = trigger.event_target();
    let (Ok(device), Ok(mut state)) = (devices.get(entity), logs.get_mut(entity)) else {
        return;
    };
    match SimulatorMediaDriver::read_console_logs(&device.udid, 30, Some(&state.filter), 150) {
        Ok(lines) => state.lines = lines,
        Err(error) => state.lines = vec![error],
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

#[cfg(test)]
mod tests {
    use super::super::SimulatorControlResponse;
    use super::*;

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
}
