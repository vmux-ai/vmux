use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_window::Window;
use tracing::warn;
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};

use super::control::RecordingControlPlugin;
use super::{
    Attempt, CaptureStage, CaptureTimeout, CleanupFailure, CurrentAttempt, EncodedDuration,
    ExitRequested, Failure, FinishSubmitted, OpenStage, OpenSubmissionOutcome, OpenSubmitted,
    PendingOpen, Phase, RecordingPhase, ReservedTemporaryDirectory, Source, StartResponded,
    StopIntent, StopReceipt, TemporaryOutputs, TerminalOutcome, TimedOut,
};
use crate::platform::PlatformCapturePlugin;
#[cfg(test)]
use crate::recording::ports::TestOpenBackend;
use crate::recording::ports::{CaptureHandle, CapturePorts, OpenRequest};
use crate::recording::{
    GIF_FPS, GIF_MAX_EDGE, RECORDING_BITRATE_BPS, RecordingStartRequest, RecordingStartResponse,
    RecordingStopRequest, RecordingStopResponse,
};
use crate::storage::{DirectoryCreated, DirectoryTreeCreated};

pub(super) struct RecordingCapturePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinishStage {
    Expire,
    Encode,
}

impl Plugin for RecordingCapturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            RecordingControlPlugin,
            PlatformCapturePlugin {
                screenshots: false,
                recording: true,
            },
        ))
        .configure_sets(
            Update,
            (
                CaptureStage::Open,
                CaptureStage::Control,
                CaptureStage::Finish,
            )
                .chain()
                .in_set(RecordingPhase::Capture),
        )
        .configure_sets(
            Update,
            (
                OpenStage::Prepare,
                OpenStage::Submit,
                OpenStage::Apply,
                OpenStage::Receive,
                OpenStage::Stop,
            )
                .chain()
                .in_set(CaptureStage::Open),
        )
        .add_systems(
            Update,
            (start, ApplyDeferred, prepare_open, ApplyDeferred)
                .chain()
                .in_set(OpenStage::Prepare),
        )
        .add_systems(
            Update,
            (ApplyDeferred, apply_open_result, ApplyDeferred)
                .chain()
                .in_set(OpenStage::Apply),
        )
        .add_systems(
            Update,
            (receive_opened, ApplyDeferred)
                .chain()
                .in_set(OpenStage::Receive),
        )
        .add_systems(Update, stop.in_set(OpenStage::Stop))
        .configure_sets(
            Update,
            (FinishStage::Expire, FinishStage::Encode)
                .chain()
                .in_set(CaptureStage::Finish),
        )
        .add_systems(
            Update,
            (expire, ApplyDeferred).chain().in_set(FinishStage::Expire),
        )
        .add_systems(
            Update,
            (finish, receive_encoded, ApplyDeferred)
                .chain()
                .in_set(FinishStage::Encode),
        );
        #[cfg(test)]
        app.add_systems(Update, submit_open_test.in_set(OpenStage::Submit));
    }
}

fn start(
    mut requests: MessageReader<RecordingStartRequest>,
    mut responses: MessageWriter<RecordingStartResponse>,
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
            responses.write(RecordingStartResponse {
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
            Source::from((
                request.target,
                request.temporary_root.clone(),
                request.output_dir.clone(),
            )),
            TemporaryOutputs::from((request.temporary_root.as_path(), entity, request.gif)),
            Deadline::<CaptureTimeout>::after(&clock, Duration::from_secs(8)),
        ));
        current.0 = Some(EntityTarget::new(entity));
    }
}

fn prepare_open(
    ports: Query<&CapturePorts>,
    requests: Query<
        (Entity, &Attempt, &Source, &TemporaryOutputs),
        (
            Without<PendingOpen>,
            Without<OpenSubmissionOutcome>,
            Without<OpenSubmitted>,
            Without<StartResponded>,
        ),
    >,
    windows: Query<(), With<Window>>,
    mut responses: MessageWriter<RecordingStartResponse>,
    mut commands: Commands,
) {
    if ports.single().is_err() {
        return;
    }
    for (entity, attempt, source, paths) in &requests {
        if !windows.contains(vmux_ecs::EntityTargetOps(source.window).entity()) {
            let error = "recording source was retired".to_string();
            responses.write(RecordingStartResponse {
                request_id: attempt.0.request_id,
                result: Err(error.clone()),
            });
            commands
                .entity(entity)
                .insert((
                    StartResponded,
                    Failure(error.clone()),
                    Phase::Failed,
                    TerminalOutcome(Err(error)),
                ))
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            continue;
        }
        if let Err(error) = DirectoryTreeCreated::try_from(source.temporary_root.as_path())
            .and_then(|_| DirectoryCreated::try_from(paths.directory.as_path()))
        {
            responses.write(RecordingStartResponse {
                request_id: attempt.0.request_id,
                result: Err(error.to_string()),
            });
            commands
                .entity(entity)
                .insert((
                    StartResponded,
                    Failure(error.to_string()),
                    Phase::Failed,
                    TerminalOutcome(Err(error.to_string())),
                ))
                .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            continue;
        }
        let request = OpenRequest {
            attempt: entity,
            window: vmux_ecs::EntityTargetOps(source.window).entity(),
            width: source.width,
            height: source.height,
            crop: source.crop,
            scale: source.scale,
            bitrate: RECORDING_BITRATE_BPS,
            frame_rate: 60,
            show_cursor: attempt.0.show_cursor,
            gif_fps: GIF_FPS,
            gif_max_edge: GIF_MAX_EDGE,
            temp_mp4: paths.mp4.clone(),
            temp_gif: paths.gif.clone(),
        };
        commands
            .entity(entity)
            .insert((ReservedTemporaryDirectory, PendingOpen(Some(request))));
    }
}

#[cfg(test)]
fn submit_open_test(
    ports: Query<&CapturePorts>,
    test_backend: Option<Res<TestOpenBackend>>,
    mut requests: Query<(Entity, &mut PendingOpen)>,
    mut commands: Commands,
) {
    let Some(backend) = test_backend else {
        return;
    };
    let Ok(ports) = ports.single() else {
        return;
    };
    for (entity, mut pending) in &mut requests {
        let Some(request) = pending.0.take() else {
            continue;
        };
        let result = backend.0.open(request, ports.completion.clone());
        commands
            .entity(entity)
            .remove::<PendingOpen>()
            .insert(OpenSubmissionOutcome(result));
    }
}

fn apply_open_result(
    results: Query<(Entity, &Attempt, &OpenSubmissionOutcome)>,
    mut responses: MessageWriter<RecordingStartResponse>,
    mut commands: Commands,
) {
    for (entity, attempt, outcome) in &results {
        commands.entity(entity).remove::<OpenSubmissionOutcome>();
        match &outcome.0 {
            Ok(()) => {
                commands.entity(entity).insert(OpenSubmitted);
            }
            Err(error) => {
                responses.write(RecordingStartResponse {
                    request_id: attempt.0.request_id,
                    result: Err(error.clone()),
                });
                commands
                    .entity(entity)
                    .insert((StartResponded, Failure(error.clone()), Phase::Canceled))
                    .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
            }
        }
    }
}

fn receive_opened(
    ports: Query<&CapturePorts>,
    mut attempts: Query<(&Attempt, &mut Phase, Option<&StartResponded>), With<Attempt>>,
    clock: Res<Clock>,
    mut responses: MessageWriter<RecordingStartResponse>,
    mut commands: Commands,
) {
    for ports in &ports {
        while let Some(receipt) = ports.opened.try_recv() {
            let Ok((attempt, mut phase, responded)) = attempts.get_mut(receipt.attempt) else {
                if let Some(handle) = receipt.handle {
                    let () = <()>::from(&handle.0);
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
                responses.write(RecordingStartResponse {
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
    mut requests: MessageReader<RecordingStopRequest>,
    current: Query<&CurrentAttempt>,
    attempts: Query<
        (
            Option<&StopIntent>,
            Option<&TerminalOutcome>,
            Option<&CleanupFailure>,
        ),
        With<Attempt>,
    >,
    mut responses: MessageWriter<RecordingStopResponse>,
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
            responses.write(RecordingStopResponse {
                request_id: request.request_id,
                result: Err("no recording available".into()),
            });
            continue;
        };
        let Ok((intent, result, cleanup)) = attempts.get(entity) else {
            responses.write(RecordingStopResponse {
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
            responses.write(RecordingStopResponse {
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
    windows: Query<(), With<Window>>,
    mut responses: MessageWriter<RecordingStartResponse>,
    mut commands: Commands,
) {
    for (entity, attempt, source, mut phase, deadline, timed_out, intent, responded, operation) in
        &mut attempts
    {
        if matches!(*phase, Phase::Complete | Phase::Failed) {
            continue;
        }
        let owner = windows.contains(vmux_ecs::EntityTargetOps(source.window).entity());
        let expired = timed_out || deadline.is_some_and(|deadline| clock.now() >= deadline.at);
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
                responses.write(RecordingStartResponse {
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
                .insert(StopIntent {
                    directory: None,
                    name: None,
                    automatic: true,
                })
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
            let () = <()>::from(&handle.0);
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
        while let Some(receipt) = ports.encoded.try_recv() {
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
