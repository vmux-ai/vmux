use std::io;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_window::Window;
use tracing::warn;
use vmux_ecs::time::{CivilDateTime, CompactMillisStamp, Local, WallClock};

use super::{
    Attempt, CleanupFailure, CurrentAttempt, EncodedDuration, Failure, FinishSubmitted,
    GifPublished, Mp4Published, OpenSubmitted, OutputPaths, ParentPrepared, Phase, RecordingPhase,
    ReservedTemporaryDirectory, Source, StopIntent, StopReceipt, TemporaryOutputs, TerminalOutcome,
};
use crate::platform::ReplacedFile;
use crate::recording::ports::CaptureHandle;
use crate::recording::{CapturedRecording, RecordingStopResponse};
use crate::storage::{DirectoryRemoved, DirectoryTreeCreated, FileMetadata, FileRemoved};

pub(super) struct RecordingDeliveryPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DeliveryStage {
    Publish,
    Finalize,
    Retire,
}

impl Plugin for RecordingDeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                DeliveryStage::Publish,
                DeliveryStage::Finalize,
                DeliveryStage::Retire,
            )
                .chain()
                .in_set(RecordingPhase::Delivery),
        )
        .add_systems(
            Update,
            (
                (select_output, prepare_parent, publish_mp4, publish_gif)
                    .chain()
                    .in_set(DeliveryStage::Publish),
                (measure, cleanup, ApplyDeferred)
                    .chain()
                    .in_set(DeliveryStage::Finalize),
                (respond, retire).chain().in_set(DeliveryStage::Retire),
            ),
        );
    }
}

fn select_output(
    mut attempts: Query<
        (Entity, &mut Phase, &Source, &TemporaryOutputs, &StopIntent),
        Without<OutputPaths>,
    >,
    mut commands: Commands,
) {
    for (entity, mut phase, source, temporary, intent) in &mut attempts {
        if *phase != Phase::Publishing {
            continue;
        }
        let timestamp = CompactMillisStamp(CivilDateTime::from(Local(WallClock))).to_string();
        match OutputPaths::try_from((
            intent.directory.as_deref(),
            intent.name.as_deref(),
            temporary.gif.is_some(),
            timestamp.as_str(),
            source.output_directory.as_path(),
        )) {
            Ok(paths) => {
                commands.entity(entity).insert(paths);
            }
            Err(error) => {
                *phase = Phase::Canceled;
                commands.entity(entity).insert(Failure(error));
            }
        }
    }
}

fn prepare_parent(
    mut attempts: Query<(Entity, &mut Phase, &Source, &OutputPaths), Without<ParentPrepared>>,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
) {
    for (entity, mut phase, source, paths) in &mut attempts {
        if *phase != Phase::Publishing {
            continue;
        }
        if !windows.contains(vmux_ecs::EntityTargetOps(source.window).entity()) {
            *phase = Phase::Canceled;
            commands
                .entity(entity)
                .insert(Failure("recording source was retired".into()));
            continue;
        }
        let result = match paths.mp4.parent() {
            Some(path) => DirectoryTreeCreated::try_from(path).map(|_| ()),
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "recording output parent is unavailable",
            )),
        };
        match result {
            Ok(()) => {
                commands.entity(entity).insert(ParentPrepared);
            }
            Err(error) => {
                *phase = Phase::Canceled;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn publish_mp4(
    mut attempts: Query<
        (Entity, &mut Phase, &Source, &TemporaryOutputs, &OutputPaths),
        (With<ParentPrepared>, Without<Mp4Published>),
    >,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
) {
    for (entity, mut phase, source, temporary, paths) in &mut attempts {
        if *phase != Phase::Publishing {
            continue;
        }
        if !windows.contains(vmux_ecs::EntityTargetOps(source.window).entity()) {
            *phase = Phase::Canceled;
            commands
                .entity(entity)
                .insert(Failure("recording source was retired".into()));
            continue;
        }
        match ReplacedFile::try_from((temporary.mp4.as_path(), paths.mp4.as_path())) {
            Ok(_) => {
                commands.entity(entity).insert(Mp4Published);
            }
            Err(error) => {
                *phase = Phase::Canceled;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn publish_gif(
    mut attempts: Query<
        (
            Entity,
            &mut Phase,
            &Source,
            &TemporaryOutputs,
            &mut OutputPaths,
        ),
        (With<Mp4Published>, Without<GifPublished>),
    >,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
) {
    for (entity, mut phase, source, temporary, mut paths) in &mut attempts {
        if *phase != Phase::Publishing {
            continue;
        }
        if !windows.contains(vmux_ecs::EntityTargetOps(source.window).entity()) {
            let _ = FileRemoved::try_from(paths.mp4.as_path());
            *phase = Phase::Canceled;
            commands
                .entity(entity)
                .insert(Failure("recording source was retired".into()));
            continue;
        }
        let result = match (&temporary.gif, &paths.gif) {
            (Some(source), Some(target)) => {
                match ReplacedFile::try_from((source.as_path(), target.as_path())) {
                    Ok(_) => Ok(true),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                    Err(error) => Err(error),
                }
            }
            _ => Ok(false),
        };
        match result {
            Ok(published) => {
                if !published {
                    paths.gif = None;
                }
                commands.entity(entity).insert(GifPublished);
            }
            Err(error) => {
                let _ = FileRemoved::try_from(paths.mp4.as_path());
                *phase = Phase::Canceled;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn measure(
    mut attempts: Query<
        (
            Entity,
            &mut Phase,
            &Source,
            &OutputPaths,
            &StopIntent,
            &EncodedDuration,
        ),
        (With<Mp4Published>, With<GifPublished>),
    >,
    windows: Query<(), With<Window>>,
    mut commands: Commands,
) {
    for (entity, mut phase, source, paths, intent, duration) in &mut attempts {
        if *phase != Phase::Publishing {
            continue;
        }
        if !windows.contains(vmux_ecs::EntityTargetOps(source.window).entity()) {
            let _ = FileRemoved::try_from(paths.mp4.as_path());
            if let Some(gif) = &paths.gif {
                let _ = FileRemoved::try_from(gif.as_path());
            }
            *phase = Phase::Canceled;
            commands
                .entity(entity)
                .insert(Failure("recording source was retired".into()));
            continue;
        }
        match FileMetadata::try_from(paths.mp4.as_path()).map(|metadata| metadata.0.len()) {
            Ok(bytes) => {
                commands
                    .entity(entity)
                    .insert(TerminalOutcome(Ok(CapturedRecording {
                        mp4_path: paths.mp4.clone(),
                        gif_path: paths.gif.clone(),
                        duration_ms: duration.0,
                        bytes,
                        auto_stopped: intent.automatic,
                    })));
                *phase = Phase::Complete;
            }
            Err(error) => {
                let _ = FileRemoved::try_from(paths.mp4.as_path());
                if let Some(gif) = &paths.gif {
                    let _ = FileRemoved::try_from(gif.as_path());
                }
                *phase = Phase::Canceled;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn cleanup(
    mut attempts: Query<
        (
            Entity,
            &mut Phase,
            &TemporaryOutputs,
            Option<&Failure>,
            Has<ReservedTemporaryDirectory>,
        ),
        (
            Without<OpenSubmitted>,
            Without<FinishSubmitted>,
            Without<CaptureHandle>,
            Without<CleanupFailure>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, mut phase, paths, failure, reserved) in &mut attempts {
        if !matches!(*phase, Phase::Canceled | Phase::Complete | Phase::Failed) {
            continue;
        }
        if reserved {
            let mut failure = None;
            for path in [Some(&paths.mp4), paths.gif.as_ref()] {
                let Some(path) = path else {
                    continue;
                };
                if let Err(error) = FileRemoved::try_from(path.as_path())
                    && error.kind() != io::ErrorKind::NotFound
                {
                    failure = Some(error);
                    break;
                }
            }
            if failure.is_none()
                && let Err(error) = DirectoryRemoved::try_from(paths.directory.as_path())
                && error.kind() != io::ErrorKind::NotFound
            {
                failure = Some(error);
            }
            match failure {
                None => {
                    commands
                        .entity(entity)
                        .remove::<ReservedTemporaryDirectory>();
                }
                Some(error) => {
                    warn!(
                        "recording: retained temporary directory {}: {}",
                        paths.directory.display(),
                        error
                    );
                    commands
                        .entity(entity)
                        .insert(CleanupFailure(error.to_string()));
                }
            }
        }
        if *phase == Phase::Canceled {
            let error = failure.map_or("recording canceled", |failure| failure.0.as_str());
            commands
                .entity(entity)
                .insert(TerminalOutcome(Err(error.into())));
            *phase = Phase::Failed;
        }
    }
}

fn respond(
    receipts: Query<(Entity, &StopReceipt)>,
    results: Query<&TerminalOutcome, With<Attempt>>,
    mut responses: MessageWriter<RecordingStopResponse>,
    mut commands: Commands,
) {
    for (entity, receipt) in &receipts {
        let Ok(result) = results.get(receipt.attempt) else {
            continue;
        };
        responses.write(RecordingStopResponse {
            request_id: receipt.request_id,
            result: result.0.clone(),
        });
        commands.entity(entity).despawn();
    }
}

fn retire(
    current: Query<&CurrentAttempt>,
    attempts: Query<(Entity, &Phase), (With<Attempt>, Without<ReservedTemporaryDirectory>)>,
    receipts: Query<&StopReceipt>,
    mut commands: Commands,
) {
    let current = current.single().ok().and_then(|current| {
        current
            .0
            .map(|target| vmux_ecs::EntityTargetOps(target).entity())
    });
    for (entity, phase) in &attempts {
        if matches!(phase, Phase::Complete | Phase::Failed)
            && Some(entity) != current
            && !receipts.iter().any(|receipt| receipt.attempt == entity)
        {
            commands.entity(entity).despawn();
        }
    }
}
