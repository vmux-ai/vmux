#[cfg(feature = "screenshots")]
use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
#[cfg(feature = "screenshots")]
use vmux_ecs::JobWake;
#[cfg(feature = "screenshots")]
use vmux_ecs::time::TimeWake;

#[cfg(feature = "recording")]
use super::RecordingControlApplied;
#[cfg(feature = "screenshots")]
use super::ScreenshotDelivered;
#[cfg(feature = "screenshots")]
use crate::WakeFn;
#[cfg(feature = "recording")]
use crate::recording::lifecycle::{OpenStage, OpenSubmissionOutcome, PendingOpen};
#[cfg(all(feature = "recording", test))]
use crate::recording::ports::TestOpenBackend;
#[cfg(feature = "screenshots")]
use crate::screenshots::{
    ScreenshotBridge, ScreenshotRequest, ScreenshotResponse, ScreenshotStage,
};

#[derive(Default)]
pub(crate) struct PlatformCapturePlugin {
    pub(crate) screenshots: bool,
    pub(crate) recording: bool,
}

impl Plugin for PlatformCapturePlugin {
    fn build(&self, app: &mut App) {
        let _ = (self.screenshots, self.recording);
        #[cfg(feature = "screenshots")]
        if self.screenshots {
            app.add_systems(Update, start_screenshots.in_set(ScreenshotStage::Start));
        }
        #[cfg(feature = "recording")]
        if self.recording {
            app.add_systems(Update, submit_open_recording.in_set(OpenStage::Submit));
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(feature = "recording")]
#[derive(Clone)]
pub(crate) enum RecordingHandle {}

#[cfg(feature = "recording")]
impl From<(&RecordingHandle, bool)> for RecordingControlApplied {
    fn from((handle, _paused): (&RecordingHandle, bool)) -> Self {
        match *handle {}
    }
}

#[cfg(feature = "recording")]
impl From<&RecordingHandle> for () {
    fn from(handle: &RecordingHandle) {
        match *handle {}
    }
}

#[cfg(feature = "screenshots")]
fn start_screenshots(
    _non_send: NonSendMarker,
    mut reader: MessageReader<ScreenshotRequest>,
    bridge: Query<&ScreenshotBridge>,
    job_wake: Option<Res<JobWake>>,
    time_wake: Option<Res<TimeWake>>,
) {
    let Ok(bridge) = bridge.single() else {
        return;
    };
    let wake = job_wake
        .map(|wake| wake.0.clone())
        .or_else(|| time_wake.map(|wake| wake.0.clone()))
        .map(|waker| Arc::new(move || waker.wake_by_ref()) as WakeFn);
    for req in reader.read() {
        let _ = (
            req.target.window,
            req.target.size.width,
            req.target.size.height,
            req.target.crop,
            &req.output_dir,
        );
        let _ = ScreenshotDelivered::from((
            &bridge.tx,
            &wake,
            ScreenshotResponse::from((req.request_id, "screenshots are only supported on macOS")),
        ));
    }
}

#[cfg(feature = "recording")]
fn submit_open_recording(
    _non_send: NonSendMarker,
    #[cfg(test)] test_backend: Option<Res<TestOpenBackend>>,
    mut requests: Query<(Entity, &mut PendingOpen)>,
    mut commands: Commands,
) {
    #[cfg(test)]
    if test_backend.is_some() {
        return;
    }
    for (entity, mut pending) in &mut requests {
        let Some(request) = pending.0.take() else {
            continue;
        };
        tracing::debug!(
            attempt = ?request.attempt,
            window = ?request.window,
            width = request.width,
            height = request.height,
            crop = ?request.crop,
            scale = request.scale,
            bitrate = request.bitrate,
            frame_rate = request.frame_rate,
            show_cursor = request.show_cursor,
            gif_fps = request.gif_fps,
            gif_max_edge = request.gif_max_edge,
            temp_mp4 = %request.temp_mp4.display(),
            temp_gif = ?request.temp_gif,
            "recording is only supported on macOS",
        );
        commands
            .entity(entity)
            .remove::<PendingOpen>()
            .insert(OpenSubmissionOutcome(Err(
                "recording is only supported on macOS".into(),
            )));
    }
}
