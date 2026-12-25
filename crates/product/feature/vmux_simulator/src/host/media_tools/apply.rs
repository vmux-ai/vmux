use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_job::BlockingTaskFailed;

use super::{
    ToolConsoleLogs, ToolScreenshot, ToolStopRecording, ToolUiConfig, ToolVisualDiff, UiConfigStep,
    VALID_CONTENT_SIZES,
};
use crate::host::device::PngHeader;
use crate::host::media_jobs::{
    BoundedCommandOutcome, MAX_LOG_STDERR_BYTES, PendingBoundedCommand, ScreenshotOutcome,
    StopRecordingOutcome, UI_CONFIG_TIMEOUT, VisualDiffTaskOutcome,
};
use crate::host::{
    SimulatorControlResponse, SimulatorScreenshot, SimulatorScreenshotResponse,
    SimulatorToolHandleSet,
};

pub(super) struct MediaToolsApplyPlugin;

impl Plugin for MediaToolsApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                screenshot.run_if(
                    any_with_component::<ScreenshotOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<ScreenshotOutcome>>),
                ),
                stop_recording.pipe(forward).run_if(
                    any_with_component::<StopRecordingOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<StopRecordingOutcome>>),
                ),
                visual_diff.pipe(forward).run_if(
                    any_with_component::<VisualDiffTaskOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<VisualDiffTaskOutcome>>),
                ),
                console_logs.pipe(forward).run_if(
                    any_with_component::<BoundedCommandOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<BoundedCommandOutcome>>),
                ),
                ui_config.pipe(forward).run_if(
                    any_with_component::<BoundedCommandOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<BoundedCommandOutcome>>),
                ),
            )
                .in_set(SimulatorToolHandleSet),
        );
    }
}

fn screenshot(
    tasks: Query<
        (
            Entity,
            &ToolScreenshot,
            Option<&ScreenshotOutcome>,
            Option<&BlockingTaskFailed<ScreenshotOutcome>>,
        ),
        Or<(
            With<ScreenshotOutcome>,
            With<BlockingTaskFailed<ScreenshotOutcome>>,
        )>,
    >,
    mut responses: MessageWriter<SimulatorScreenshotResponse>,
    mut commands: Commands,
) {
    for (entity, tool, outcome, failed) in &tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(ScreenshotOutcome(Ok(png))), _) => {
                match Option::<(u32, u32)>::from(PngHeader(png)) {
                    Some((width, height)) => Ok(SimulatorScreenshot {
                        path: tool.path.to_string_lossy().into_owned(),
                        png: png.clone(),
                        width,
                        height,
                    }),
                    None => Err("simulator screenshot is not a valid PNG".to_string()),
                }
            }
            (Some(ScreenshotOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        responses.write(SimulatorScreenshotResponse {
            request_id: tool.request_id,
            result,
        });
    }
}

fn stop_recording(
    tasks: Query<
        (
            Entity,
            &ToolStopRecording,
            Option<&StopRecordingOutcome>,
            Option<&BlockingTaskFailed<StopRecordingOutcome>>,
        ),
        Or<(
            With<StopRecordingOutcome>,
            With<BlockingTaskFailed<StopRecordingOutcome>>,
        )>,
    >,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let mut responses = Vec::new();
    for (entity, tool, outcome, failed) in &tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(StopRecordingOutcome(Ok(()))), _) => {
                Ok(format!("recording saved: {}", tool.saved))
            }
            (Some(StopRecordingOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        responses.push(SimulatorControlResponse {
            request_id: tool.request_id,
            result,
        });
    }
    responses
}

fn visual_diff(
    tasks: Query<
        (
            Entity,
            &ToolVisualDiff,
            Option<&VisualDiffTaskOutcome>,
            Option<&BlockingTaskFailed<VisualDiffTaskOutcome>>,
        ),
        Or<(
            With<VisualDiffTaskOutcome>,
            With<BlockingTaskFailed<VisualDiffTaskOutcome>>,
        )>,
    >,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let mut responses = Vec::new();
    for (entity, tool, outcome, failed) in &tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(VisualDiffTaskOutcome(Ok(saved))), _) => Ok(format!(
                "diff {:.2}% ({}/{} px, {}x{}) saved to {}",
                f64::from(saved.diff_ratio_bps) / 100.0,
                saved.mismatched_pixels,
                saved.total_pixels,
                saved.width,
                saved.height,
                saved.diff_path.display()
            )),
            (Some(VisualDiffTaskOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        responses.push(SimulatorControlResponse {
            request_id: tool.request_id,
            result,
        });
    }
    responses
}

fn console_logs(
    tasks: Query<
        (
            Entity,
            &ToolConsoleLogs,
            Option<&BoundedCommandOutcome>,
            Option<&BlockingTaskFailed<BoundedCommandOutcome>>,
        ),
        Or<(
            With<BoundedCommandOutcome>,
            With<BlockingTaskFailed<BoundedCommandOutcome>>,
        )>,
    >,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let mut responses = Vec::new();
    for (entity, tool, outcome, failed) in &tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(BoundedCommandOutcome(Ok((stdout, stderr, ok)))), _) => {
                if !ok {
                    Err(format!(
                        "simulator console logs failed: {}",
                        String::from_utf8_lossy(stderr).trim()
                    ))
                } else {
                    let needle = tool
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
                    let cap = tool.limit.clamp(1, 500);
                    if lines.len() > cap {
                        lines.drain(..lines.len() - cap);
                    }
                    Ok(lines.join("\n"))
                }
            }
            (Some(BoundedCommandOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        responses.push(SimulatorControlResponse {
            request_id: tool.request_id,
            result,
        });
    }
    responses
}

fn ui_config(
    mut tasks: Query<
        (
            Entity,
            &mut ToolUiConfig,
            Option<&BoundedCommandOutcome>,
            Option<&BlockingTaskFailed<BoundedCommandOutcome>>,
        ),
        Or<(
            With<BoundedCommandOutcome>,
            With<BlockingTaskFailed<BoundedCommandOutcome>>,
        )>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) -> Vec<SimulatorControlResponse> {
    let mut responses = Vec::new();
    for (entity, mut tool, outcome, failed) in &mut tasks {
        let label = match tool.step {
            UiConfigStep::Appearance => "appearance",
            UiConfigStep::ContentSize => "content_size",
        };
        let step_result = match (outcome, failed) {
            (Some(BoundedCommandOutcome(Ok((_, _, true)))), _) => Ok(()),
            (Some(BoundedCommandOutcome(Ok((_, stderr, false)))), _) => Err(format!(
                "could not set simulator {label}: {}",
                String::from_utf8_lossy(stderr).trim()
            )),
            (Some(BoundedCommandOutcome(Err(error))), _) => {
                Err(format!("could not set simulator {label}: {error}"))
            }
            (None, Some(failed)) => {
                Err(format!("could not set simulator {label}: {}", failed.error))
            }
            (None, None) => continue,
        };
        if let Err(error) = step_result {
            commands.entity(entity).despawn();
            responses.push(SimulatorControlResponse {
                request_id: tool.request_id,
                result: Err(error),
            });
            continue;
        }
        let entry = format!("{label}={}", tool.current_value);
        tool.applied.push(entry);
        let Some(content_size) = tool.remaining_content_size.take() else {
            commands.entity(entity).despawn();
            responses.push(SimulatorControlResponse {
                request_id: tool.request_id,
                result: Ok(tool.applied.join(", ")),
            });
            continue;
        };
        if !VALID_CONTENT_SIZES.contains(&content_size.as_str()) {
            commands.entity(entity).despawn();
            responses.push(SimulatorControlResponse {
                request_id: tool.request_id,
                result: Err(format!("invalid simulator content_size: {content_size}")),
            });
            continue;
        }
        tool.step = UiConfigStep::ContentSize;
        tool.current_value = content_size.clone();
        commands
            .entity(entity)
            .remove::<(
                BoundedCommandOutcome,
                BlockingTaskFailed<BoundedCommandOutcome>,
            )>()
            .insert(PendingBoundedCommand {
                program: "xcrun".to_string(),
                args: vec![
                    "simctl".to_string(),
                    "ui".to_string(),
                    tool.udid.clone(),
                    "content_size".to_string(),
                    content_size,
                ],
                timeout: UI_CONFIG_TIMEOUT,
                max_stdout: MAX_LOG_STDERR_BYTES,
            });
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
    }
    responses
}

fn forward(
    In(outcomes): In<Vec<SimulatorControlResponse>>,
    mut responses: MessageWriter<SimulatorControlResponse>,
) {
    for response in outcomes {
        responses.write(response);
    }
}
