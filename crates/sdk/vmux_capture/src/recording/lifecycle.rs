use std::path::{Component as PathComponent, Path, PathBuf};

use bevy_app::{App, AppExit, Last, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_window::Window;
use vmux_ecs::time::{
    CivilDateTime, CompactNanosStamp, Deadline, DeadlinePlugin, DeadlineReached, TimeWake, Utc,
    WallClock,
};
use vmux_ecs::{EntityTarget, JobWake};

use super::ports::{CapturePorts, OpenRequest};
use super::{
    CapturedRecording, RECORDING_MAX_EDGE, RecordingCancelRequest, RecordingFinishRequest,
    RecordingPauseRequest, RecordingResumeRequest, RecordingStartRequest, RecordingStartResponse,
    RecordingStatus, RecordingStopRequest, RecordingStopResponse,
};
use crate::platform::CompletionDelivered;
use crate::{CropRect, Size, Target};
use capture::RecordingCapturePlugin;
use delivery::RecordingDeliveryPlugin;

mod capture;
mod control;
mod delivery;
#[cfg(test)]
mod tests;

pub struct RecordingPlugin;

#[vmux_ecs::system_set]
pub struct RecordingSet;

#[vmux_ecs::system_set]
enum RecordingPhase {
    Wake,
    Capture,
    Delivery,
    Project,
}

#[vmux_ecs::system_set]
enum CaptureStage {
    Open,
    Control,
    Finish,
}

#[vmux_ecs::system_set]
pub(crate) enum OpenStage {
    Prepare,
    Submit,
    Apply,
    Receive,
    Stop,
}

#[derive(Component)]
pub(crate) struct PendingOpen(pub(crate) Option<OpenRequest>);

#[derive(Component)]
pub(crate) struct OpenSubmissionOutcome(pub(crate) Result<(), String>);

struct CaptureTimeout;

impl Plugin for RecordingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<CaptureTimeout>::default(),
            RecordingCapturePlugin,
            RecordingDeliveryPlugin,
        ))
        .add_observer(on_timeout)
        .add_message::<AppExit>()
        .add_message::<RecordingStartRequest>()
        .add_message::<RecordingStartResponse>()
        .add_message::<RecordingStopRequest>()
        .add_message::<RecordingStopResponse>()
        .add_message::<RecordingPauseRequest>()
        .add_message::<RecordingResumeRequest>()
        .add_message::<RecordingFinishRequest>()
        .add_message::<RecordingCancelRequest>()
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
                .in_set(RecordingSet),
        )
        .add_systems(Update, sync_wake.in_set(RecordingPhase::Wake))
        .add_systems(Update, project.in_set(RecordingPhase::Project))
        .add_systems(Last, exit);
    }
}

#[derive(Component, Default)]
#[require(RecordingStatus)]
struct CurrentAttempt(Option<EntityTarget<Attempt>>);

#[derive(Component)]
#[require(Phase)]
struct Attempt(RecordingStartRequest);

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

#[derive(Component)]
pub(crate) struct Source {
    window: EntityTarget<Window>,
    temporary_root: PathBuf,
    output_directory: PathBuf,
    width: u32,
    height: u32,
    crop: Option<CropRect>,
    scale: f64,
}

impl From<(Target, PathBuf, PathBuf)> for Source {
    fn from((capture, temporary_root, output_directory): (Target, PathBuf, PathBuf)) -> Self {
        let raw_size = match capture.crop {
            Some(crop) => Size::from((crop.w, crop.h)),
            None => capture.size,
        };
        let size = Size::from((raw_size, RECORDING_MAX_EDGE));
        Self {
            window: EntityTarget::new(capture.window),
            temporary_root,
            output_directory,
            width: size.width,
            height: size.height,
            crop: capture.crop,
            scale: capture.scale,
        }
    }
}

#[derive(Component)]
struct TemporaryOutputs {
    directory: PathBuf,
    mp4: PathBuf,
    gif: Option<PathBuf>,
}

impl From<(&Path, Entity, bool)> for TemporaryOutputs {
    fn from((root, attempt, gif): (&Path, Entity, bool)) -> Self {
        let stamp = CompactNanosStamp(CivilDateTime::from(Utc(WallClock)));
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
    directory: Option<PathBuf>,
    name: Option<String>,
    automatic: bool,
}

#[derive(Component)]
struct EncodedDuration(u64);

#[derive(Component)]
struct OutputPaths {
    mp4: PathBuf,
    gif: Option<PathBuf>,
}

impl TryFrom<(Option<&Path>, Option<&str>, bool, &str, &Path)> for OutputPaths {
    type Error = String;

    fn try_from(
        (directory, name, gif, timestamp, default_directory): (
            Option<&Path>,
            Option<&str>,
            bool,
            &str,
            &Path,
        ),
    ) -> Result<Self, Self::Error> {
        let directory = match directory {
            Some(raw) => {
                let raw_text = raw.to_string_lossy();
                let has_parent = raw
                    .components()
                    .any(|component| matches!(component, PathComponent::ParentDir));
                if !raw.is_absolute()
                    || has_parent
                    || raw_text.contains('\0')
                    || raw_text.chars().any(char::is_control)
                {
                    return Err(format!(
                        "invalid recording output directory: {}",
                        raw.display()
                    ));
                }
                raw.to_path_buf()
            }
            None => default_directory.to_path_buf(),
        };
        let name = match name {
            Some(raw) => {
                if raw.is_empty()
                    || raw.contains(['/', '\\', '\0'])
                    || raw.chars().any(char::is_control)
                {
                    return Err(format!("invalid recording output name: {raw:?}"));
                }
                let mut components = Path::new(raw).components();
                match (components.next(), components.next()) {
                    (Some(PathComponent::Normal(_)), None) => raw.to_string(),
                    _ => return Err(format!("invalid recording output name: {raw:?}")),
                }
            }
            None => format!("vmux-{timestamp}"),
        };
        Ok(Self {
            mp4: directory.join(format!("{name}.mp4")),
            gif: gif.then(|| directory.join(format!("{name}.gif"))),
        })
    }
}

#[derive(Component)]
struct ParentPrepared;

#[derive(Component)]
struct Mp4Published;

#[derive(Component)]
struct GifPublished;

#[derive(Component)]
struct TerminalOutcome(Result<CapturedRecording, String>);

fn spawn(mut commands: Commands, job_wake: Option<Res<JobWake>>, time_wake: Option<Res<TimeWake>>) {
    let wake = time_wake
        .map(|wake| wake.0.clone())
        .or_else(|| job_wake.map(|wake| wake.0.clone()));
    commands.spawn((
        Name::new("Recording capture"),
        CurrentAttempt::default(),
        CapturePorts::from(wake),
    ));
}

fn sync_wake(
    job_wake: Option<Res<JobWake>>,
    time_wake: Option<Res<TimeWake>>,
    mut runtime: Query<&mut CapturePorts>,
) {
    let Some(waker) = time_wake
        .as_deref()
        .map(|wake| &wake.0)
        .or_else(|| job_wake.as_deref().map(|wake| &wake.0))
    else {
        return;
    };
    for mut ports in &mut runtime {
        ports.wake = Some(waker.clone());
        let _ = CompletionDelivered::from((&ports.completion, waker));
    }
}

fn project(
    mut current: Query<(&CurrentAttempt, &mut RecordingStatus)>,
    attempts: Query<&Phase, With<Attempt>>,
) {
    for (current, mut status) in &mut current {
        *status = match current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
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
    mut starts: MessageWriter<RecordingStartResponse>,
    wake: Option<Res<TimeWake>>,
    mut commands: Commands,
) {
    let Ok((runtime, ports, pending)) = runtime.single() else {
        return;
    };
    let has_active_attempt = attempts
        .iter()
        .any(|(_, _, phase, _)| !matches!(*phase, Phase::Complete | Phase::Failed));
    if pending.is_none() && !has_active_attempt {
        return;
    }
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
        if matches!(*phase, Phase::Complete | Phase::Failed) {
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
            starts.write(RecordingStartResponse {
                request_id: attempt.0.request_id,
                result: Err(error.into()),
            });
            commands.entity(entity).insert(StartResponded);
        }
    }
    if waiting {
        commands.entity(runtime).insert(ExitRequested(requested));
        if let Some(wake) = &ports.wake {
            wake.wake_by_ref();
        }
        if let Some(wake) = wake {
            wake.0.wake_by_ref();
        }
    } else {
        commands.entity(runtime).remove::<ExitRequested>();
        exits.write(requested);
    }
}
