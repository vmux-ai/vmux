use std::collections::{HashMap, HashSet};
use std::env;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{Arc, Mutex};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, Selected};

use super::attachment::Attempt;
use super::media::{SimulatorRecordingState, TempMediaPath};
use super::media_jobs::{
    CONSOLE_LOG_TIMEOUT, MAX_LOG_STDERR_BYTES, MAX_LOG_STDOUT_BYTES, PendingBoundedCommand,
    PendingScreenshot, PendingStopRecording, PendingVisualDiff, UI_CONFIG_TIMEOUT,
};
use super::{
    Axe, SimulatorControlResponse, SimulatorDevice, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorToolHandleSet, ViewSelector,
};
use crate::SimulatorPlugin;
use crate::storage::simctl::{SimctlProcess, SimctlStartRecordingFn};

pub(super) use diff::{PngVisualDiff, VisualDiffOutcome};

mod apply;
mod diff;

const VALID_CONTENT_SIZES: &[&str] = &[
    "extra-small",
    "small",
    "medium",
    "large",
    "extra-large",
    "extra-extra-large",
    "extra-extra-extra-large",
    "accessibility-medium",
    "accessibility-large",
    "accessibility-extra-large",
    "accessibility-extra-extra-large",
    "accessibility-extra-extra-extra-large",
];

pub(super) struct SimulatorMediaToolsPlugin;

impl Plugin for SimulatorMediaToolsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(apply::MediaToolsApplyPlugin)
            .add_message::<SimulatorScreenshotRequest>()
            .add_message::<SimulatorScreenshotResponse>()
            .add_message::<SimulatorRecordVideoRequest>()
            .add_message::<VisualDiffToolRequest>()
            .add_message::<ConsoleLogsToolRequest>()
            .add_message::<SimulatorUiConfigToolRequest>()
            .add_systems(
                PostUpdate,
                (
                    capture_screenshot.run_if(on_message::<SimulatorScreenshotRequest>),
                    control_recording
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorRecordVideoRequest>),
                    request_visual_diff
                        .pipe(send_control_responses)
                        .run_if(on_message::<VisualDiffToolRequest>),
                    read_console_logs
                        .pipe(send_control_responses)
                        .run_if(on_message::<ConsoleLogsToolRequest>),
                    apply_ui_config
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorUiConfigToolRequest>),
                )
                    .in_set(SimulatorToolHandleSet),
            );
    }
}

#[derive(Component)]
struct ToolScreenshot {
    request_id: [u8; 16],
    path: PathBuf,
}

#[derive(Component)]
struct ToolStopRecording {
    request_id: [u8; 16],
    saved: String,
}

#[derive(Component)]
struct ToolVisualDiff {
    request_id: [u8; 16],
}

#[derive(Component)]
struct ToolConsoleLogs {
    request_id: [u8; 16],
    filter: Option<String>,
    limit: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UiConfigStep {
    Appearance,
    ContentSize,
}

#[derive(Component)]
struct ToolUiConfig {
    request_id: [u8; 16],
    udid: String,
    step: UiConfigStep,
    current_value: String,
    remaining_content_size: Option<String>,
    applied: Vec<String>,
}

#[derive(Message, Clone)]
pub struct SimulatorRecordVideoRequest {
    pub request_id: [u8; 16],
    pub start: bool,
    pub output: Option<String>,
}

#[derive(Message, Clone)]
pub struct VisualDiffToolRequest {
    pub request_id: [u8; 16],
    pub baseline: String,
    pub current: Option<String>,
    pub diff_output: Option<String>,
}

#[derive(Message, Clone)]
pub struct ConsoleLogsToolRequest {
    pub request_id: [u8; 16],
    pub seconds: u32,
    pub filter: Option<String>,
    pub limit: usize,
}

#[derive(Message, Clone)]
pub struct SimulatorUiConfigToolRequest {
    pub request_id: [u8; 16],
    pub appearance: Option<String>,
    pub content_size: Option<String>,
}

fn capture_screenshot(
    mut requests: MessageReader<SimulatorScreenshotRequest>,
    mut responses: MessageWriter<SimulatorScreenshotResponse>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorDevice, &Axe), Without<Attempt>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let Some((_, device, axe)) = ViewSelector(active)
            .select(attachments.iter().map(|(entity, _, _)| entity))
            .and_then(|entity| attachments.get(entity).ok())
        else {
            responses.write(SimulatorScreenshotResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let path = env::temp_dir().join(format!(
            "vmux-simulator-{}-{:02x}{:02x}{:02x}{:02x}.png",
            process::id(),
            request.request_id[0],
            request.request_id[1],
            request.request_id[2],
            request.request_id[3]
        ));
        commands.spawn((
            OperationBundle::named("simulator-tool-screenshot"),
            ToolScreenshot {
                request_id: request.request_id,
                path: path.clone(),
            },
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
}

fn control_recording(
    mut requests: MessageReader<SimulatorRecordVideoRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorDevice, Option<&SimulatorRecordingState>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut started_this_tick = HashMap::new();
    let mut stopped_this_tick: HashSet<Entity> = HashSet::new();
    let mut responses = Vec::new();
    for request in requests.read() {
        let request_id = request.request_id;
        let Some((entity, device, recording)) = ViewSelector(active)
            .select(attachments.iter().map(|(e, _, _)| e))
            .and_then(|entity| attachments.get(entity).ok())
        else {
            responses.push(SimulatorControlResponse {
                request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let active_rec = (!stopped_this_tick.contains(&entity))
            .then(|| recording.map(|r| (r.output_path.clone(), Arc::clone(&r.handle))))
            .flatten();
        if request.start {
            let result = if let Some(existing) = started_this_tick
                .get(&entity)
                .map(|(p, _): &(String, _)| p.clone())
                .or_else(|| active_rec.map(|(p, _)| p))
            {
                Ok(format!("already recording to {existing}"))
            } else {
                request
                    .output
                    .as_deref()
                    .map(|raw| {
                        String::try_from(super::tool::SimulatorPathCheck {
                            raw,
                            field: "simulator_record_video.output",
                            roots: None,
                        })
                        .map(PathBuf::from)
                    })
                    .transpose()
                    .and_then(|opt| {
                        let path =
                            opt.unwrap_or_else(|| PathBuf::from(TempMediaPath("recording", "mp4")));
                        let child = SimctlStartRecordingFn::from(SimctlProcess(Path::new(
                            "xcrun",
                        )))(&device.udid, &path)?;
                        let saved = path.to_string_lossy().into_owned();
                        let handle = Arc::new(Mutex::new(Some(child)));
                        started_this_tick.insert(entity, (saved.clone(), Arc::clone(&handle)));
                        stopped_this_tick.remove(&entity);
                        commands.entity(entity).insert(SimulatorRecordingState {
                            output_path: saved.clone(),
                            handle,
                        });
                        Ok(format!("recording started: {saved}"))
                    })
            };
            responses.push(SimulatorControlResponse { request_id, result });
        } else if let Some((saved, handle)) = started_this_tick.remove(&entity).or(active_rec) {
            stopped_this_tick.insert(entity);
            let child = handle.lock().ok().and_then(|mut guard| guard.take());
            commands.entity(entity).remove::<SimulatorRecordingState>();
            commands.spawn((
                OperationBundle::named("simulator-tool-stop-recording"),
                ToolStopRecording {
                    request_id,
                    saved: saved.clone(),
                },
                PendingStopRecording {
                    handle: Arc::new(Mutex::new(child)),
                    verify_output: Some(PathBuf::from(&saved)),
                },
            ));
            if let Some(wake) = wake.as_ref() {
                wake.0.wake_by_ref();
            }
        } else {
            responses.push(SimulatorControlResponse {
                request_id,
                result: Err("no simulator recording is active".to_string()),
            });
        }
    }
    responses
}

fn request_visual_diff(
    mut requests: MessageReader<VisualDiffToolRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorDevice, &Axe)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let capture = if request.current.is_some() {
            None
        } else if let Some((_, device, axe)) = ViewSelector(active)
            .select(attachments.iter().map(|(e, _, _)| e))
            .and_then(|entity| attachments.get(entity).ok())
        {
            Some((axe.path.clone(), device.udid.clone()))
        } else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err(
                    "no iOS Simulator is attached and no current screenshot path provided"
                        .to_string(),
                ),
            });
            continue;
        };
        let validated = String::try_from(super::tool::SimulatorPathCheck {
            raw: &request.baseline,
            field: "simulator_visual_diff.baseline",
            roots: None,
        })
        .and_then(|baseline| {
            let current = request
                .current
                .as_deref()
                .map(|raw| {
                    String::try_from(super::tool::SimulatorPathCheck {
                        raw,
                        field: "simulator_visual_diff.current",
                        roots: None,
                    })
                    .map(PathBuf::from)
                })
                .transpose()?;
            let diff = request
                .diff_output
                .as_deref()
                .map(|raw| {
                    String::try_from(super::tool::SimulatorPathCheck {
                        raw,
                        field: "simulator_visual_diff.diff_output",
                        roots: None,
                    })
                    .map(PathBuf::from)
                })
                .transpose()?;
            Ok((PathBuf::from(baseline), current, diff))
        });
        let (baseline_path, current_path, diff_output) = match validated {
            Ok(paths) => paths,
            Err(error) => {
                responses.push(SimulatorControlResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        commands.spawn((
            OperationBundle::named("simulator-tool-visual-diff"),
            ToolVisualDiff {
                request_id: request.request_id,
            },
            PendingVisualDiff {
                baseline_path,
                current_path,
                capture,
                diff_output,
            },
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
    }
    responses
}

fn read_console_logs(
    mut requests: MessageReader<ConsoleLogsToolRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let Some((_, device)) = ViewSelector(active)
            .select(attachments.iter().map(|(e, _)| e))
            .and_then(|entity| attachments.get(entity).ok())
        else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let clamped_secs = request.seconds.clamp(1, 300);
        commands.spawn((
            OperationBundle::named("simulator-tool-console-logs"),
            ToolConsoleLogs {
                request_id: request.request_id,
                filter: request.filter.clone(),
                limit: request.limit,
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
                    format!("{clamped_secs}s"),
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
    responses
}

fn apply_ui_config(
    mut requests: MessageReader<SimulatorUiConfigToolRequest>,
    active: Query<Entity, With<Selected<SimulatorPlugin>>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let Some((_, device)) = ViewSelector(active)
            .select(attachments.iter().map(|(e, _)| e))
            .and_then(|entity| attachments.get(entity).ok())
        else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let (step, flag, value, remaining_content_size) =
            if let Some(appearance) = &request.appearance {
                if !matches!(appearance.as_str(), "light" | "dark") {
                    responses.push(SimulatorControlResponse {
                        request_id: request.request_id,
                        result: Err(format!("invalid simulator appearance: {appearance}")),
                    });
                    continue;
                }
                (
                    UiConfigStep::Appearance,
                    "appearance",
                    appearance.clone(),
                    request.content_size.clone(),
                )
            } else if let Some(content_size) = &request.content_size {
                if !VALID_CONTENT_SIZES.contains(&content_size.as_str()) {
                    responses.push(SimulatorControlResponse {
                        request_id: request.request_id,
                        result: Err(format!("invalid simulator content_size: {content_size}")),
                    });
                    continue;
                }
                (
                    UiConfigStep::ContentSize,
                    "content_size",
                    content_size.clone(),
                    None,
                )
            } else {
                responses.push(SimulatorControlResponse {
                    request_id: request.request_id,
                    result: Ok(String::new()),
                });
                continue;
            };
        commands.spawn((
            OperationBundle::named("simulator-tool-ui-config"),
            ToolUiConfig {
                request_id: request.request_id,
                udid: device.udid.clone(),
                step,
                current_value: value.clone(),
                remaining_content_size,
                applied: Vec::new(),
            },
            PendingBoundedCommand {
                program: "xcrun".to_string(),
                args: vec![
                    "simctl".to_string(),
                    "ui".to_string(),
                    device.udid.clone(),
                    flag.to_string(),
                    value,
                ],
                timeout: UI_CONFIG_TIMEOUT,
                max_stdout: MAX_LOG_STDERR_BYTES,
            },
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
    }
    responses
}

fn send_control_responses(
    In(outcomes): In<Vec<SimulatorControlResponse>>,
    mut responses: MessageWriter<SimulatorControlResponse>,
) {
    for response in outcomes {
        responses.write(response);
    }
}
