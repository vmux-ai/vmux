use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use vmux_ecs::time::Deadline;

use super::{
    Attempt, CaptureStage, CaptureTimeout, CurrentAttempt, Failure, Phase, StartResponded,
    StopIntent, TimedOut,
};
#[cfg(not(test))]
use crate::recording::ports::CaptureControl;
use crate::recording::ports::CaptureHandle;
use crate::recording::{
    CaptureRecordingCancelRequest, CaptureRecordingFinishRequest, CaptureRecordingPauseRequest,
    CaptureRecordingResumeRequest, CaptureRecordingStartResponse,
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
    mut requests: MessageReader<CaptureRecordingCancelRequest>,
    current: Query<&CurrentAttempt>,
    mut attempts: Query<(&Attempt, &mut Phase, Option<&StartResponded>), With<Attempt>>,
    mut responses: MessageWriter<CaptureRecordingStartResponse>,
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
}

fn pause(
    _non_send: NonSendMarker,
    mut requests: MessageReader<CaptureRecordingPauseRequest>,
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
        handle.0.pause();
        *phase = Phase::Paused;
    }
}

fn resume(
    _non_send: NonSendMarker,
    mut requests: MessageReader<CaptureRecordingResumeRequest>,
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
        handle.0.resume();
        *phase = Phase::Capturing;
    }
}

fn request_finish(
    mut requests: MessageReader<CaptureRecordingFinishRequest>,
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
        commands.entity(entity).insert(StopIntent::automatic());
    }
}
