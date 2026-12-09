use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use tracing::warn;
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};

use super::{
    Attempt, CaptureTimeout, CleanupFailure, CurrentAttempt, EncodedDuration, ExitRequested,
    Failure, FinishSubmitted, OpenSubmitted, Phase, RecordingPhase, ReservedTemporaryDirectory,
    Scope, Source, StartResponded, StopIntent, StopReceipt, TemporaryOutputs, TerminalResult,
    TimedOut,
};
use crate::driver::fs::CaptureFsIo;
use crate::recording::ports::{CaptureHandle, CapturePorts, OpenRequest};
use crate::recording::{
    CaptureRecordingCancelRequest, CaptureRecordingFinishRequest, CaptureRecordingPauseRequest,
    CaptureRecordingResumeRequest, CaptureRecordingStartRequest, CaptureRecordingStartResponse,
    CaptureRecordingStopRequest, CaptureRecordingStopResponse, GIF_FPS, GIF_MAX_EDGE,
    RECORDING_BITRATE_BPS,
};

pub(super) struct RecordingCapturePlugin;

impl Plugin for RecordingCapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                start,
                ApplyDeferred,
                open,
                receive_opened,
                ApplyDeferred,
                stop,
                control,
                expire,
                ApplyDeferred,
                finish,
                receive_encoded,
                ApplyDeferred,
            )
                .chain()
                .in_set(RecordingPhase::Capture),
        );
    }
}

fn start(
    mut requests: MessageReader<CaptureRecordingStartRequest>,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
    mut runtime: Query<(&mut CurrentAttempt, Has<ExitRequested>)>,
    attempts: Query<&Phase, With<Attempt>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Ok((mut current, exiting)) = runtime.single_mut() else {
        return;
    };
    for request in requests.read() {
        let error = if exiting {
            Some("application is exiting".into())
        } else if current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
            .is_some_and(|entity| {
                !attempts
                    .get(entity)
                    .is_ok_and(|phase| matches!(phase, Phase::Complete | Phase::Failed))
            })
        {
            Some("a recording is already in progress; stop it first".into())
        } else {
            None
        };
        if let Some(error) = error {
            responses.write(CaptureRecordingStartResponse {
                request_id: request.request_id,
                result: Err(error),
            });
            continue;
        }
        let entity = commands
            .spawn(OperationBundle::named("recording.capture"))
            .id();
        commands.entity(entity).insert((
            Name::new("Recording attempt"),
            OperationRetained,
            Attempt(request.clone()),
            Source::new(
                request.target,
                request.temporary_root.clone(),
                request.output_dir.clone(),
            ),
            TemporaryOutputs::new(&request.temporary_root, entity, request.gif),
            Deadline::<CaptureTimeout>::after(&clock, Duration::from_secs(8)),
        ));
        current.0 = Some(EntityTarget::new(entity));
    }
}

fn open(
    _non_send: NonSendMarker,
    ports: Query<&CapturePorts>,
    requests: Query<
        (Entity, &Source, &TemporaryOutputs),
        (
            With<Attempt>,
            Without<OpenSubmitted>,
            Without<StartResponded>,
        ),
    >,
    scope: Scope,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
    attempts: Query<&Attempt>,
    mut commands: Commands,
) {
    let Ok(ports) = ports.single() else {
        return;
    };
    for (entity, source, paths) in &requests {
        if !scope.valid(source) {
            let request = attempts.get(entity).unwrap();
            let error = "recording source was retired".to_string();
            responses.write(CaptureRecordingStartResponse {
                request_id: request.0.request_id,
                result: Err(error.clone()),
            });
            commands
                .entity(entity)
                .insert((
                    StartResponded,
                    Failure(error.clone()),
                    Phase::Failed,
                    TerminalResult(Err(error)),
                ))
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            continue;
        }
        if let Err(error) = CaptureFsIo::create_dir_all(&source.temporary_root)
            .and_then(|()| CaptureFsIo::create_dir(&paths.directory))
        {
            let request = attempts.get(entity).unwrap();
            responses.write(CaptureRecordingStartResponse {
                request_id: request.0.request_id,
                result: Err(error.to_string()),
            });
            commands
                .entity(entity)
                .insert((
                    StartResponded,
                    Failure(error.to_string()),
                    Phase::Failed,
                    TerminalResult(Err(error.to_string())),
                ))
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            continue;
        }
        commands.entity(entity).insert(ReservedTemporaryDirectory);
        let request = OpenRequest {
            attempt: entity,
            window: vmux_ecs::EntityTargetOps(source.window).entity(),
            width: source.width,
            height: source.height,
            crop: source.crop,
            scale: source.scale,
            bitrate: RECORDING_BITRATE_BPS,
            frame_rate: 60,
            show_cursor: attempts.get(entity).is_ok_and(|a| a.0.show_cursor),
            gif_fps: GIF_FPS,
            gif_max_edge: GIF_MAX_EDGE,
            temp_mp4: paths.mp4.clone(),
            temp_gif: paths.gif.clone(),
        };
        match ports.backend.open(request, ports.completion.clone()) {
            Ok(()) => {
                commands.entity(entity).insert(OpenSubmitted);
            }
            Err(error) => {
                let request = attempts.get(entity).unwrap();
                responses.write(CaptureRecordingStartResponse {
                    request_id: request.0.request_id,
                    result: Err(error.clone()),
                });
                commands
                    .entity(entity)
                    .insert((StartResponded, Failure(error), Phase::Canceled))
                    .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            }
        }
    }
}

fn receive_opened(
    ports: Query<&CapturePorts>,
    mut attempts: Query<(&Attempt, &mut Phase, Option<&StartResponded>), With<Attempt>>,
    clock: Res<Clock>,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
    mut commands: Commands,
) {
    for ports in &ports {
        while let Ok(receipt) = ports.opened.try_recv() {
            let Ok((attempt, mut phase, responded)) = attempts.get_mut(receipt.attempt) else {
                if let Some(handle) = receipt.handle {
                    handle.0.finish();
                }
                continue;
            };
            if *phase != Phase::Preparing && *phase != Phase::Canceled {
                continue;
            }
            commands
                .entity(receipt.attempt)
                .remove::<(OpenSubmitted, Deadline<CaptureTimeout>, TimedOut)>();
            if let Some(handle) = receipt.handle {
                commands.entity(receipt.attempt).insert(handle);
            }
            if *phase == Phase::Canceled {
                continue;
            }
            if responded.is_none() {
                responses.write(CaptureRecordingStartResponse {
                    request_id: attempt.0.request_id,
                    result: receipt
                        .result
                        .as_ref()
                        .map(|_| attempt.0.max_secs)
                        .map_err(Clone::clone),
                });
                commands.entity(receipt.attempt).insert(StartResponded);
            }
            match receipt.result {
                Ok(_) => {
                    *phase = Phase::Capturing;
                    commands
                        .entity(receipt.attempt)
                        .insert(Deadline::<CaptureTimeout>::after(
                            &clock,
                            Duration::from_secs(u64::from(attempt.0.max_secs)),
                        ));
                }
                Err(error) => {
                    *phase = Phase::Canceled;
                    commands.entity(receipt.attempt).insert(Failure(error));
                }
            }
        }
    }
}

fn stop(
    mut requests: MessageReader<CaptureRecordingStopRequest>,
    current: Query<&CurrentAttempt>,
    attempts: Query<
        (
            Option<&StopIntent>,
            Option<&TerminalResult>,
            Option<&CleanupFailure>,
        ),
        With<Attempt>,
    >,
    mut responses: MessageWriter<CaptureRecordingStopResponse>,
    mut commands: Commands,
) {
    let entity = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    });
    let mut accepted = false;
    for request in requests.read() {
        let Some(entity) = entity else {
            responses.write(CaptureRecordingStopResponse {
                request_id: request.request_id,
                result: Err("no recording available".into()),
            });
            continue;
        };
        let Ok((intent, result, cleanup)) = attempts.get(entity) else {
            responses.write(CaptureRecordingStopResponse {
                request_id: request.request_id,
                result: Err("recording attempt is unavailable".into()),
            });
            continue;
        };
        if let Some(result) = result {
            if let Some(cleanup) = cleanup {
                warn!("recording: retrying retained cleanup: {}", cleanup.0);
                commands.entity(entity).remove::<CleanupFailure>();
            }
            responses.write(CaptureRecordingStopResponse {
                request_id: request.request_id,
                result: result.0.clone(),
            });
            continue;
        }
        commands.spawn((
            OperationBundle::named("recording.stop"),
            OperationRetained,
            StopReceipt {
                attempt: entity,
                request_id: request.request_id,
            },
        ));
        if intent.is_none() && !accepted {
            commands.entity(entity).insert(StopIntent {
                directory: request.dir.clone(),
                name: request.name.clone(),
                automatic: false,
            });
            accepted = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn control(
    _non_send: NonSendMarker,
    mut pause: MessageReader<CaptureRecordingPauseRequest>,
    mut resume: MessageReader<CaptureRecordingResumeRequest>,
    mut done: MessageReader<CaptureRecordingFinishRequest>,
    mut cancel: MessageReader<CaptureRecordingCancelRequest>,
    current: Query<&CurrentAttempt>,
    mut attempts: Query<
        (
            &Attempt,
            &mut Phase,
            Option<&CaptureHandle>,
            Option<&StopIntent>,
            Option<&StartResponded>,
        ),
        With<Attempt>,
    >,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
    mut commands: Commands,
) {
    let pause = pause.read().count() > 0;
    let resume = resume.read().count() > 0;
    let done = done.read().count() > 0;
    let cancel_reason = cancel.read().last().map(|request| {
        request
            .reason
            .clone()
            .unwrap_or_else(|| "recording canceled".into())
    });
    let Some(entity) = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    }) else {
        return;
    };
    let Ok((attempt, mut phase, handle, intent, responded)) = attempts.get_mut(entity) else {
        return;
    };
    if let Some(reason) = cancel_reason
        && !matches!(*phase, Phase::Complete | Phase::Failed)
        && *phase != Phase::Canceled
    {
        if responded.is_none() {
            responses.write(CaptureRecordingStartResponse {
                request_id: attempt.0.request_id,
                result: Err(reason.clone()),
            });
            commands.entity(entity).insert(StartResponded);
        }
        *phase = Phase::Canceled;
        commands
            .entity(entity)
            .insert(Failure(reason))
            .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
        return;
    }
    if pause
        && *phase == Phase::Capturing
        && let Some(handle) = handle
    {
        handle.0.pause();
        *phase = Phase::Paused;
    }
    if resume
        && *phase == Phase::Paused
        && let Some(handle) = handle
    {
        handle.0.resume();
        *phase = Phase::Capturing;
    }
    if done && intent.is_none() && !matches!(*phase, Phase::Complete | Phase::Failed) {
        commands.entity(entity).insert(StopIntent::automatic());
    }
}

fn expire(
    mut attempts: Query<(
        Entity,
        &Attempt,
        &Source,
        &mut Phase,
        Option<&Deadline<CaptureTimeout>>,
        Has<TimedOut>,
        Option<&StopIntent>,
        Option<&StartResponded>,
        &OperationState,
    )>,
    clock: Res<Clock>,
    scope: Scope,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
    mut commands: Commands,
) {
    for (entity, attempt, source, mut phase, deadline, timed_out, intent, responded, operation) in
        &mut attempts
    {
        if matches!(*phase, Phase::Complete | Phase::Failed) {
            continue;
        }
        let owner = scope.valid(source);
        let expired = timed_out
            || deadline
                .is_some_and(|deadline| vmux_ecs::time::DeadlineOps(deadline).is_due(&clock));
        if !owner || *operation == OperationState::Canceled || expired && *phase == Phase::Preparing
        {
            let error = if !owner {
                "recording source was retired"
            } else if *operation == OperationState::Canceled {
                "recording operation was canceled"
            } else {
                "timed out preparing capture"
            };
            if responded.is_none() {
                responses.write(CaptureRecordingStartResponse {
                    request_id: attempt.0.request_id,
                    result: Err(error.into()),
                });
                commands.entity(entity).insert(StartResponded);
            }
            *phase = Phase::Canceled;
            commands
                .entity(entity)
                .insert(Failure(error.into()))
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
        } else if expired && intent.is_none() {
            commands
                .entity(entity)
                .insert(StopIntent::automatic())
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
        }
    }
}

fn finish(
    _non_send: NonSendMarker,
    mut attempts: Query<
        (Entity, &mut Phase, &CaptureHandle, Option<&StopIntent>),
        Without<FinishSubmitted>,
    >,
    mut commands: Commands,
) {
    for (entity, mut phase, handle, intent) in &mut attempts {
        if *phase == Phase::Canceled
            || intent.is_some() && matches!(*phase, Phase::Capturing | Phase::Paused)
        {
            handle.0.clone().finish();
            if *phase != Phase::Canceled {
                *phase = Phase::Finalizing;
            }
            commands
                .entity(entity)
                .insert(FinishSubmitted)
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
        }
    }
}

fn receive_encoded(
    ports: Query<&CapturePorts>,
    mut attempts: Query<(&mut Phase, Option<&FinishSubmitted>), With<Attempt>>,
    mut commands: Commands,
) {
    for ports in &ports {
        while let Ok(receipt) = ports.encoded.try_recv() {
            let Ok((mut phase, submitted)) = attempts.get_mut(receipt.attempt) else {
                continue;
            };
            if submitted.is_none() || !matches!(*phase, Phase::Finalizing | Phase::Canceled) {
                continue;
            }
            commands
                .entity(receipt.attempt)
                .remove::<CaptureHandle>()
                .remove::<FinishSubmitted>();
            if *phase == Phase::Canceled {
                continue;
            }
            match receipt.result {
                Ok(duration) => {
                    *phase = Phase::Publishing;
                    commands
                        .entity(receipt.attempt)
                        .insert(EncodedDuration(duration));
                }
                Err(error) => {
                    *phase = Phase::Canceled;
                    commands.entity(receipt.attempt).insert(Failure(error));
                }
            }
        }
    }
}
