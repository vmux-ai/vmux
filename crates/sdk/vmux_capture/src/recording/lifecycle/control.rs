use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use vmux_ecs::time::Deadline;

use super::{
    Attempt, CaptureStage, CaptureTimeout, CurrentAttempt, Failure, Phase, StartResponded,
    StopIntent, TimedOut,
};
use crate::platform::RecordingControlApplied;
use crate::recording::ports::CaptureHandle;
use crate::recording::{
    RecordingCancelRequest, RecordingFinishRequest, RecordingPauseRequest, RecordingResumeRequest,
    RecordingStartResponse,
};

pub(super) struct RecordingControlPlugin;

impl Plugin for RecordingControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (cancel, pause, resume, request_finish)
                .chain()
                .in_set(CaptureStage::Control),
        );
    }
}

fn cancel(
    mut requests: MessageReader<RecordingCancelRequest>,
    current: Query<&CurrentAttempt>,
    mut attempts: Query<(&Attempt, &mut Phase, Option<&StartResponded>), With<Attempt>>,
    mut responses: MessageWriter<RecordingStartResponse>,
    mut commands: Commands,
) {
    let Some(reason) = requests.read().last().map(|request| {
        request
            .reason
            .clone()
            .unwrap_or_else(|| "recording canceled".into())
    }) else {
        return;
    };
    let Some(entity) = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    }) else {
        return;
    };
    let Ok((attempt, mut phase, responded)) = attempts.get_mut(entity) else {
        return;
    };
    if matches!(*phase, Phase::Complete | Phase::Failed | Phase::Canceled) {
        return;
    }
    if responded.is_none() {
        responses.write(RecordingStartResponse {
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
}

fn pause(
    _non_send: NonSendMarker,
    mut requests: MessageReader<RecordingPauseRequest>,
    current: Query<&CurrentAttempt>,
    mut attempts: Query<(&mut Phase, Option<&CaptureHandle>), With<Attempt>>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Some(entity) = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    }) else {
        return;
    };
    let Ok((mut phase, handle)) = attempts.get_mut(entity) else {
        return;
    };
    if *phase == Phase::Capturing
        && let Some(handle) = handle
    {
        let _ = RecordingControlApplied::from((&handle.0, true));
        *phase = Phase::Paused;
    }
}

fn resume(
    _non_send: NonSendMarker,
    mut requests: MessageReader<RecordingResumeRequest>,
    current: Query<&CurrentAttempt>,
    mut attempts: Query<(&mut Phase, Option<&CaptureHandle>), With<Attempt>>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Some(entity) = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    }) else {
        return;
    };
    let Ok((mut phase, handle)) = attempts.get_mut(entity) else {
        return;
    };
    if *phase == Phase::Paused
        && let Some(handle) = handle
    {
        let _ = RecordingControlApplied::from((&handle.0, false));
        *phase = Phase::Capturing;
    }
}

fn request_finish(
    mut requests: MessageReader<RecordingFinishRequest>,
    current: Query<&CurrentAttempt>,
    attempts: Query<(&Phase, Option<&StopIntent>), With<Attempt>>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Some(entity) = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    }) else {
        return;
    };
    let Ok((phase, intent)) = attempts.get(entity) else {
        return;
    };
    if intent.is_none() && !matches!(*phase, Phase::Complete | Phase::Failed | Phase::Canceled) {
        commands.entity(entity).insert(StopIntent {
            directory: None,
            name: None,
            automatic: true,
        });
    }
}
