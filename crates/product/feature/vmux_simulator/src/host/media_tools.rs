use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use image::{ImageFormat, Rgba, RgbaImage};
use vmux_ecs::{JobWake, TaskPoll};
use vmux_job::Job;

use super::media::{MediaPathGenerator, SimulatorRecordingState};
use super::media_jobs::{
    CaptureScreenshotJob, ReadConsoleLogsJob, ReadMediaFileJob, SetAppearanceJob,
    SetContentSizeJob, StartRecordingJob, StopRecordingJob, WriteMediaFileJob,
};
use super::{
    ActiveSimulatorView, Axe, SimulatorControlResponse, SimulatorDevice, SimulatorToolHandleSet,
    ViewSelector,
};

pub(super) struct SimulatorMediaToolsPlugin;

impl Plugin for SimulatorMediaToolsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SimulatorRecordVideoRequest>()
            .add_message::<SimulatorVisualDiffToolRequest>()
            .add_message::<SimulatorConsoleLogsToolRequest>()
            .add_message::<SimulatorUiConfigToolRequest>()
            .add_systems(
                PostUpdate,
                (
                    handle_record_tool
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorRecordVideoRequest>),
                    handle_visual_diff_tool
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorVisualDiffToolRequest>),
                    handle_console_logs_tool
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorConsoleLogsToolRequest>),
                    handle_ui_config_tool
                        .pipe(send_control_responses)
                        .run_if(on_message::<SimulatorUiConfigToolRequest>),
                    poll_tasks
                        .pipe(send_control_responses)
                        .run_if(any_with_component::<PendingMediaToolTask>),
                )
                    .in_set(SimulatorToolHandleSet),
            );
    }
}

#[derive(Component)]
struct PendingMediaToolTask {
    request_id: [u8; 16],
    task: Task<Result<String, String>>,
}

#[derive(Message, Clone)]
pub struct SimulatorRecordVideoRequest {
    pub request_id: [u8; 16],
    pub start: bool,
    pub output: Option<String>,
}

#[derive(Message, Clone)]
pub struct SimulatorVisualDiffToolRequest {
    pub request_id: [u8; 16],
    pub baseline: String,
    pub current: Option<String>,
    pub diff_output: Option<String>,
}

#[derive(Message, Clone)]
pub struct SimulatorConsoleLogsToolRequest {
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

pub(super) struct VisualDiffOutcome {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) mismatched_pixels: u64,
    pub(super) total_pixels: u64,
    pub(super) diff_ratio_bps: u32,
    pub(super) diff_png: Vec<u8>,
}

pub(super) struct PngVisualDiff<'a> {
    pub(super) baseline: &'a [u8],
    pub(super) current: &'a [u8],
    pub(super) channel_threshold: u8,
}

impl PngVisualDiff<'_> {
    pub(super) fn compare(&self) -> Result<VisualDiffOutcome, String> {
        let base_img = image::load_from_memory_with_format(self.baseline, ImageFormat::Png)
            .map_err(|error| format!("invalid baseline PNG: {error}"))?
            .to_rgba8();
        let curr_img = image::load_from_memory_with_format(self.current, ImageFormat::Png)
            .map_err(|error| format!("invalid current PNG: {error}"))?
            .to_rgba8();
        if base_img.dimensions() != curr_img.dimensions() {
            return Err(format!(
                "visual diff dimension mismatch: baseline {}x{} vs current {}x{}",
                base_img.width(),
                base_img.height(),
                curr_img.width(),
                curr_img.height()
            ));
        }
        let (width, height) = base_img.dimensions();
        let total_pixels = u64::from(width) * u64::from(height);
        let mut mismatched_pixels = 0u64;
        let mut diff_img = RgbaImage::new(width, height);
        for (x, y, base_px) in base_img.enumerate_pixels() {
            let curr_px = curr_img.get_pixel(x, y);
            let changed = (0..4).any(|channel| {
                base_px[channel].abs_diff(curr_px[channel]) > self.channel_threshold
            });
            if changed {
                mismatched_pixels += 1;
                diff_img.put_pixel(x, y, Rgba([239, 68, 68, 255]));
            } else {
                let luma = ((u16::from(curr_px[0]) * 77
                    + u16::from(curr_px[1]) * 150
                    + u16::from(curr_px[2]) * 29)
                    >> 8) as u8;
                let dimmed = luma / 2;
                diff_img.put_pixel(x, y, Rgba([dimmed, dimmed, dimmed, 255]));
            }
        }
        let diff_ratio_bps = mismatched_pixels
            .saturating_mul(10_000)
            .checked_div(total_pixels)
            .unwrap_or(0)
            .min(10_000) as u32;
        let mut diff_png = Vec::new();
        diff_img
            .write_to(&mut Cursor::new(&mut diff_png), ImageFormat::Png)
            .map_err(|error| format!("failed to encode diff PNG: {error}"))?;
        Ok(VisualDiffOutcome {
            width,
            height,
            mismatched_pixels,
            total_pixels,
            diff_ratio_bps,
            diff_png,
        })
    }
}

fn handle_record_tool(
    mut requests: MessageReader<SimulatorRecordVideoRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice, Option<&SimulatorRecordingState>)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut started_this_tick = HashMap::new();
    let mut stopped_this_tick: HashSet<Entity> = HashSet::new();
    let mut responses = Vec::new();
    for request in requests.read() {
        let Some(entity) = ViewSelector(active).select(attachments.iter().map(|(e, _, _)| e))
        else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let (_, device, recording) = attachments.get(entity).unwrap();
        if request.start {
            if let Some(existing_path) = started_this_tick
                .get(&entity)
                .map(|(path, _): &(String, _)| path.clone())
                .or_else(|| {
                    (!stopped_this_tick.contains(&entity))
                        .then(|| recording.map(|rec| rec.output_path.clone()))
                        .flatten()
                })
            {
                responses.push(SimulatorControlResponse {
                    request_id: request.request_id,
                    result: Ok(format!("already recording to {existing_path}")),
                });
                continue;
            }
            let path = match super::tool::SimulatorPathCheck::validate_optional(
                request.output.as_deref(),
                "simulator_record_video.output",
            ) {
                Ok(Some(valid)) => valid,
                Ok(None) => MediaPathGenerator::temp_file("recording", "mp4"),
                Err(error) => {
                    responses.push(SimulatorControlResponse {
                        request_id: request.request_id,
                        result: Err(error),
                    });
                    continue;
                }
            };
            let result = StartRecordingJob {
                udid: device.udid.clone(),
                output: path.clone(),
            }
            .run()
            .map(|child| {
                let saved = path.to_string_lossy().into_owned();
                let handle = Arc::new(Mutex::new(Some(child)));
                started_this_tick.insert(entity, (saved.clone(), Arc::clone(&handle)));
                stopped_this_tick.remove(&entity);
                commands.entity(entity).insert(SimulatorRecordingState {
                    output_path: saved.clone(),
                    handle,
                });
                format!("recording started: {saved}")
            });
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result,
            });
        } else if let Some((saved, handle)) = started_this_tick.remove(&entity).or_else(|| {
            (!stopped_this_tick.contains(&entity))
                .then(|| recording.map(|rec| (rec.output_path.clone(), Arc::clone(&rec.handle))))
                .flatten()
        }) {
            stopped_this_tick.insert(entity);
            let child = handle.lock().ok().and_then(|mut guard| guard.take());
            let stop_handle = Arc::new(Mutex::new(child));
            commands.entity(entity).remove::<SimulatorRecordingState>();
            let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
            commands.spawn(PendingMediaToolTask {
                request_id: request.request_id,
                task: IoTaskPool::get().spawn(async move {
                    let result = StopRecordingJob {
                        handle: stop_handle,
                        verify_output: Some(PathBuf::from(&saved)),
                    }
                    .run()
                    .map(|()| format!("recording saved: {saved}"));
                    if let Some(wake) = wake {
                        wake.wake();
                    }
                    result
                }),
            });
        } else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no simulator recording is active".to_string()),
            });
        }
    }
    responses
}

fn handle_visual_diff_tool(
    mut requests: MessageReader<SimulatorVisualDiffToolRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice, &Axe)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let capture = if request.current.is_some() {
            None
        } else if let Some(entity) =
            ViewSelector(active).select(attachments.iter().map(|(e, _, _)| e))
        {
            let (_, device, axe) = attachments.get(entity).unwrap();
            Some((device.clone(), axe.clone()))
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
        let validated = super::tool::SimulatorPathCheck(&request.baseline)
            .validate("simulator_visual_diff.baseline")
            .and_then(|baseline| {
                let current = super::tool::SimulatorPathCheck::validate_optional(
                    request.current.as_deref(),
                    "simulator_visual_diff.current",
                )?;
                let diff = super::tool::SimulatorPathCheck::validate_optional(
                    request.diff_output.as_deref(),
                    "simulator_visual_diff.diff_output",
                )?;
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
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands.spawn(PendingMediaToolTask {
            request_id: request.request_id,
            task: IoTaskPool::get().spawn(async move {
                let result = (|| {
                    let baseline = ReadMediaFileJob {
                        path: baseline_path,
                    }
                    .run()?;
                    let current_bytes = if let Some(path) = current_path {
                        ReadMediaFileJob { path }.run()?
                    } else if let Some((device, axe)) = capture {
                        let temp = MediaPathGenerator::temp_file("diff-current", "png");
                        let captured = CaptureScreenshotJob {
                            axe: axe.path,
                            udid: device.udid,
                            path: temp.clone(),
                        }
                        .run();
                        let _ = std::fs::remove_file(&temp);
                        captured?
                    } else {
                        return Err("no current screenshot source available".to_string());
                    };
                    let outcome = PngVisualDiff {
                        baseline: &baseline,
                        current: &current_bytes,
                        channel_threshold: 4,
                    }
                    .compare()?;
                    let diff_path =
                        diff_output.unwrap_or_else(|| MediaPathGenerator::temp_file("diff", "png"));
                    WriteMediaFileJob {
                        path: diff_path.clone(),
                        bytes: outcome.diff_png,
                    }
                    .run()?;
                    Ok(format!(
                        "diff {:.2}% ({}/{} px, {}x{}) saved to {}",
                        f64::from(outcome.diff_ratio_bps) / 100.0,
                        outcome.mismatched_pixels,
                        outcome.total_pixels,
                        outcome.width,
                        outcome.height,
                        diff_path.display()
                    ))
                })();
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
    responses
}

fn handle_console_logs_tool(
    mut requests: MessageReader<SimulatorConsoleLogsToolRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let Some(entity) = ViewSelector(active).select(attachments.iter().map(|(e, _)| e)) else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let (_, device) = attachments.get(entity).unwrap();
        let udid = device.udid.clone();
        let seconds = request.seconds;
        let filter = request.filter.clone();
        let limit = request.limit;
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands.spawn(PendingMediaToolTask {
            request_id: request.request_id,
            task: IoTaskPool::get().spawn(async move {
                let result = ReadConsoleLogsJob {
                    udid,
                    seconds,
                    filter,
                    limit,
                }
                .run()
                .map(|lines| lines.join("\n"));
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
    responses
}

fn handle_ui_config_tool(
    mut requests: MessageReader<SimulatorUiConfigToolRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let active = active.iter().next();
    let mut responses = Vec::new();
    for request in requests.read() {
        let Some(entity) = ViewSelector(active).select(attachments.iter().map(|(e, _)| e)) else {
            responses.push(SimulatorControlResponse {
                request_id: request.request_id,
                result: Err("no iOS Simulator is attached".to_string()),
            });
            continue;
        };
        let (_, device) = attachments.get(entity).unwrap();
        let udid = device.udid.clone();
        let appearance = request.appearance.clone();
        let content_size = request.content_size.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands.spawn(PendingMediaToolTask {
            request_id: request.request_id,
            task: IoTaskPool::get().spawn(async move {
                let mut applied = Vec::new();
                let mut err = None;
                if let Some(appearance) = appearance {
                    match (SetAppearanceJob {
                        udid: udid.clone(),
                        appearance: appearance.clone(),
                    })
                    .run()
                    {
                        Ok(()) => applied.push(format!("appearance={appearance}")),
                        Err(message) => err = Some(message),
                    }
                }
                if err.is_none()
                    && let Some(content_size) = content_size
                {
                    match (SetContentSizeJob {
                        udid,
                        content_size: content_size.clone(),
                    })
                    .run()
                    {
                        Ok(()) => applied.push(format!("content_size={content_size}")),
                        Err(message) => err = Some(message),
                    }
                }
                let result = match err {
                    Some(message) => Err(message),
                    None => Ok(applied.join(", ")),
                };
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
    responses
}

fn poll_tasks(
    mut tasks: Query<(Entity, &mut PendingMediaToolTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let poll = TaskPoll(wake.as_deref());
    let mut responses = Vec::new();
    for (entity, mut pending) in &mut tasks {
        let Some(result) = poll.poll(&mut pending.task) else {
            continue;
        };
        responses.push(SimulatorControlResponse {
            request_id: pending.request_id,
            result,
        });
        commands.entity(entity).despawn();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba(pixel));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn identical_pngs_report_zero_visual_diff() {
        let baseline = solid_png(4, 4, [24, 32, 48, 255]);
        let current = solid_png(4, 4, [24, 32, 48, 255]);
        let outcome = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 0);
        assert_eq!(outcome.total_pixels, 16);
        assert_eq!(outcome.diff_ratio_bps, 0);
        assert!(!outcome.diff_png.is_empty());
    }

    #[test]
    fn differing_pngs_report_exact_ratio_and_crimson_highlights() {
        let baseline = solid_png(2, 2, [20, 20, 20, 255]);
        let mut curr = RgbaImage::from_pixel(2, 2, Rgba([20, 20, 20, 255]));
        curr.put_pixel(1, 0, Rgba([220, 220, 220, 255]));
        let mut current = Vec::new();
        curr.write_to(&mut Cursor::new(&mut current), ImageFormat::Png)
            .unwrap();

        let outcome = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 1);
        assert_eq!(outcome.total_pixels, 4);
        assert_eq!(outcome.diff_ratio_bps, 2500);
        let decoded = image::load_from_memory_with_format(&outcome.diff_png, ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(*decoded.get_pixel(1, 0), Rgba([239, 68, 68, 255]));
    }

    #[test]
    fn dimension_mismatch_returns_error() {
        let baseline = solid_png(4, 4, [0, 0, 0, 255]);
        let current = solid_png(8, 4, [0, 0, 0, 255]);
        let error = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .err()
        .unwrap();
        assert!(error.contains("dimension mismatch"));
    }
}
