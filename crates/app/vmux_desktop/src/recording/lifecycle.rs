use std::path::PathBuf;
use std::sync::Arc;

use bevy::prelude::*;
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
use vmux_ecs::time::{Deadline, DeadlinePlugin, DeadlineReached, TimeWake};
use vmux_input::{
    RecordStartRequest, RecordStartResponse, RecordStopRequest, RecordStopResponse, RecordingInfo,
};

use super::{RECORDING_MAX_EDGE, RecordingStatus};
use crate::capture_output::{CaptureSize, CropRect, ResolvedCapture};
use crate::driver::recording::CapturePorts;
use capture::RecordingCapturePlugin;
use delivery::RecordingDeliveryPlugin;

mod capture;
mod delivery;
#[cfg(test)]
mod tests;

pub(crate) struct RecordingPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RecordingPhase {
    Wake,
    Capture,
    Delivery,
    Project,
}

struct CaptureTimeout;

impl Plugin for RecordingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<CaptureTimeout>::default(),
            RecordingCapturePlugin,
            RecordingDeliveryPlugin,
        ))
        .add_observer(on_timeout)
        .add_message::<RecordStartRequest>()
        .add_message::<AppExit>()
        .add_message::<RecordStartResponse>()
        .add_message::<RecordStopRequest>()
        .add_message::<RecordStopResponse>()
        .add_message::<PauseRecording>()
        .add_message::<ResumeRecording>()
        .add_message::<FinishRecording>()
        .add_systems(Startup, spawn)
        .configure_sets(
            Update,
            (
                RecordingPhase::Wake,
                RecordingPhase::Capture,
                RecordingPhase::Delivery,
                RecordingPhase::Project,
            )
                .chain()
                .after(vmux_command::WriteCommandRequests),
        )
        .add_systems(Update, sync_wake.in_set(RecordingPhase::Wake))
        .add_systems(Update, project.in_set(RecordingPhase::Project))
        .add_systems(Last, exit);
    }
}

#[derive(Message)]
pub(crate) struct PauseRecording;

#[derive(Message)]
pub(crate) struct ResumeRecording;

#[derive(Message)]
pub(crate) struct FinishRecording;

#[derive(Component, Default)]
#[require(RecordingStatus)]
struct CurrentAttempt(Option<vmux_ecs::EntityTarget<Attempt>>);

impl CurrentAttempt {
    fn entity(&self) -> Option<Entity> {
        self.0.map(|target| target.entity())
    }
}

#[derive(Component)]
#[require(Phase)]
struct Attempt(RecordStartRequest);

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Preparing,
    Capturing,
    Paused,
    Finalizing,
    Publishing,
    Complete,
    Failed,
    Canceled,
}

impl Phase {
    fn settled(self) -> bool {
        matches!(self, Self::Complete | Self::Failed)
    }
}

#[derive(Component)]
pub(super) struct Source {
    window: vmux_ecs::EntityTarget<Window>,
    profile: vmux_ecs::EntityTarget<ActiveProfile>,
    identity: vmux_profile::Profile,
    namespace: PathBuf,
    temporary_root: PathBuf,
    output_directory: PathBuf,
    width: u32,
    height: u32,
    crop: Option<CropRect>,
    scale: f64,
}

impl Source {
    fn new(
        capture: ResolvedCapture,
        profile: Entity,
        identity: vmux_profile::Profile,
        paths: &vmux_profile::ProfilePaths,
        output_directory: PathBuf,
    ) -> Self {
        let size = match capture.crop {
            Some(crop) => CaptureSize::new(crop.w, crop.h),
            None => capture.size,
        }
        .downscaled(RECORDING_MAX_EDGE);
        Self {
            window: vmux_ecs::EntityTarget::new(capture.window),
            profile: vmux_ecs::EntityTarget::new(profile),
            identity,
            namespace: paths.shared_data(),
            temporary_root: paths.recording(),
            output_directory,
            width: size.width,
            height: size.height,
            crop: capture.crop,
            scale: capture.scale,
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct Scope<'w, 's> {
    windows: Query<'w, 's, (), With<Window>>,
    profiles: Query<'w, 's, (&'static ActiveProfile, &'static ProfileDirectories)>,
}

impl Scope<'_, '_> {
    fn valid(&self, source: &Source) -> bool {
        self.windows.contains(source.window.entity())
            && self
                .profiles
                .get(source.profile.entity())
                .is_ok_and(|(profile, paths)| {
                    profile.0 == source.identity && paths.0.shared_data() == source.namespace
                })
    }
}

#[derive(Component)]
struct TemporaryOutputs {
    directory: PathBuf,
    mp4: PathBuf,
    gif: Option<PathBuf>,
}

impl TemporaryOutputs {
    fn new(root: &std::path::Path, attempt: Entity, gif: bool) -> Self {
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S-%9f");
        let directory = root.join(format!(".vmux-recording-{stamp}-{}", attempt.to_bits()));
        Self {
            mp4: directory.join("recording.mp4"),
            gif: gif.then(|| directory.join("recording.gif")),
            directory,
        }
    }
}

#[derive(Component)]
struct ReservedTemporaryDirectory;

#[derive(Component)]
struct OpenSubmitted;

#[derive(Component)]
struct FinishSubmitted;

#[derive(Component)]
struct StartResponded;

#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct CleanupFailure(String);

#[derive(Component)]
struct ExitRequested(AppExit);

#[derive(Component)]
struct TimedOut;

fn on_timeout(reached: On<DeadlineReached<CaptureTimeout>>, mut commands: Commands) {
    commands.entity(reached.entity).try_insert(TimedOut);
}

#[derive(Component)]
struct StopReceipt {
    attempt: Entity,
    request_id: [u8; 16],
}

#[derive(Component)]
struct StopIntent {
    directory: Option<String>,
    name: Option<String>,
    automatic: bool,
}

impl StopIntent {
    fn automatic() -> Self {
        Self {
            directory: None,
            name: None,
            automatic: true,
        }
    }
}

#[derive(Component)]
struct EncodedDuration(u64);

#[derive(Component)]
struct OutputPaths {
    mp4: PathBuf,
    gif: Option<PathBuf>,
}

#[derive(Component)]
struct ParentPrepared;

#[derive(Component)]
struct Mp4Published;

#[derive(Component)]
struct GifPublished;

#[derive(Component)]
struct TerminalResult(Result<RecordingInfo, String>);

fn spawn(mut commands: Commands, wake: Option<Res<TimeWake>>) {
    let wake = wake.map(|wake| {
        let wake = wake.clone();
        Arc::new(move || wake.wake()) as super::WakeFn
    });
    commands.spawn((
        Name::new("Recording capture"),
        CurrentAttempt::default(),
        CapturePorts::new(wake),
    ));
}

fn sync_wake(
    wake: Option<Res<TimeWake>>,
    runtime: Query<Entity, With<CapturePorts>>,
    attempts: Query<(), With<Attempt>>,
    mut commands: Commands,
) {
    let Some(wake) = wake else {
        return;
    };
    if !wake.is_changed() || !attempts.is_empty() {
        return;
    }
    let Ok(entity) = runtime.single() else {
        return;
    };
    let wake = wake.clone();
    commands
        .entity(entity)
        .insert(CapturePorts::new(Some(Arc::new(move || wake.wake()))));
}

fn project(
    mut current: Query<(&CurrentAttempt, &mut RecordingStatus)>,
    attempts: Query<&Phase, With<Attempt>>,
) {
    for (current, mut status) in &mut current {
        *status = match current
            .entity()
            .and_then(|entity| attempts.get(entity).ok())
        {
            Some(Phase::Capturing) => RecordingStatus::Recording,
            Some(Phase::Paused) => RecordingStatus::Paused,
            _ => RecordingStatus::Idle,
        };
    }
}

fn exit(
    mut exits: ResMut<Messages<AppExit>>,
    runtime: Query<(Entity, &CapturePorts, Option<&ExitRequested>)>,
    mut attempts: Query<(Entity, &Attempt, &mut Phase, Has<StartResponded>), With<Attempt>>,
    mut starts: MessageWriter<RecordStartResponse>,
    wake: Option<Res<TimeWake>>,
    mut commands: Commands,
) {
    let Ok((runtime, ports, pending)) = runtime.single() else {
        return;
    };
    let mut requested = pending.map(|pending| pending.0.clone());
    for exit in exits.drain() {
        if requested.as_ref().is_none_or(|current| !current.is_error()) {
            requested = Some(exit);
        }
    }
    let Some(requested) = requested else {
        return;
    };
    let mut waiting = false;
    for (entity, attempt, mut phase, responded) in &mut attempts {
        if phase.settled() {
            continue;
        }
        waiting = true;
        *phase = Phase::Canceled;
        let error = "recording canceled by application exit";
        commands
            .entity(entity)
            .insert(Failure(error.into()))
            .remove::<(Deadline<CaptureTimeout>, TimedOut)>();
        if !responded {
            starts.write(RecordStartResponse {
                request_id: attempt.0.request_id,
                result: Err(error.into()),
            });
            commands.entity(entity).insert(StartResponded);
        }
    }
    if waiting {
        commands.entity(runtime).insert(ExitRequested(requested));
        ports.wake();
        if let Some(wake) = wake {
            wake.wake();
        }
    } else {
        commands.entity(runtime).remove::<ExitRequested>();
        exits.write(requested);
    }
}
