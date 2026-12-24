use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_job::BlockingTaskFailed;

use super::{
    ToolConsoleLogs, ToolStopRecording, ToolUiConfig, ToolVisualDiff, UiConfigStep,
    VALID_CONTENT_SIZES,
};
use crate::host::media_jobs::{
    BoundedCommandOutcome, MAX_LOG_STDERR_BYTES, PendingBoundedCommand, StopRecordingOutcome,
    UI_CONFIG_TIMEOUT, VisualDiffTaskOutcome,
};
use crate::host::{SimulatorControlResponse, SimulatorToolHandleSet};

pub(super) struct MediaToolsApplyPlugin;

impl Plugin for MediaToolsApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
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

type CompletedToolStops<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolStopRecording,
        Option<&'static StopRecordingOutcome>,
        Option<&'static BlockingTaskFailed<StopRecordingOutcome>>,
    ),
    Or<(
        With<StopRecordingOutcome>,
        With<BlockingTaskFailed<StopRecordingOutcome>>,
    )>,
>;

type CompletedToolDiffs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolVisualDiff,
        Option<&'static VisualDiffTaskOutcome>,
        Option<&'static BlockingTaskFailed<VisualDiffTaskOutcome>>,
    ),
    Or<(
        With<VisualDiffTaskOutcome>,
        With<BlockingTaskFailed<VisualDiffTaskOutcome>>,
    )>,
>;

type CompletedToolLogs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolConsoleLogs,
        Option<&'static BoundedCommandOutcome>,
        Option<&'static BlockingTaskFailed<BoundedCommandOutcome>>,
    ),
    Or<(
        With<BoundedCommandOutcome>,
        With<BlockingTaskFailed<BoundedCommandOutcome>>,
    )>,
>;

type CompletedToolUiConfigs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut ToolUiConfig,
        Option<&'static BoundedCommandOutcome>,
        Option<&'static BlockingTaskFailed<BoundedCommandOutcome>>,
    ),
    Or<(
        With<BoundedCommandOutcome>,
        With<BlockingTaskFailed<BoundedCommandOutcome>>,
    )>,
>;

fn stop_recording(
    tasks: CompletedToolStops,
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

fn visual_diff(tasks: CompletedToolDiffs, mut commands: Commands) -> Vec<SimulatorControlResponse> {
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

fn console_logs(tasks: CompletedToolLogs, mut commands: Commands) -> Vec<SimulatorControlResponse> {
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
    mut tasks: CompletedToolUiConfigs,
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
