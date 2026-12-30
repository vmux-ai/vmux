use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Busy;
use vmux_ecs::cli::CliOutcome;

use super::{
    Attempt, CheckStep, CheckedManifest, DownloadStep, Downloaded, Guard, HandedOffProcess,
    HandoffStep, InspectStep, Inspected, Installation, Lease, Manifest, Preferences, PublishStep,
    PublishedArtifact, Running, SaveStep, Saved, SpawnedRunning, Step, StepFailed,
};
use crate::package::storage::installer::{
    AcquiredUpdateLock, CheckedReleaseManifest, DownloadedRelease, HandedOffRelease,
    LoadedPreferences, Published, PublishedRelease, SavedPreferences, Verified,
};
use crate::platform::SignalChecked;

pub(super) struct WorkersPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StartPhase {
    Inspect,
    Save,
    Check,
    Download,
    Publish,
    Handoff,
}

impl bevy_app::Plugin for WorkersPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                StartPhase::Inspect,
                StartPhase::Save,
                StartPhase::Check,
                StartPhase::Download,
                StartPhase::Publish,
                StartPhase::Handoff,
            )
                .chain()
                .in_set(Step::Start),
        )
        .add_systems(
            Update,
            (
                receive_inspect,
                receive_save,
                receive_check,
                receive_download,
                receive_publish,
                receive_handoff,
            )
                .in_set(Step::Receive),
        )
        .add_systems(
            Update,
            (
                (start_inspect, ApplyDeferred)
                    .chain()
                    .in_set(StartPhase::Inspect),
                (start_save, ApplyDeferred).chain().in_set(StartPhase::Save),
                (start_check, ApplyDeferred)
                    .chain()
                    .in_set(StartPhase::Check),
                (start_download, ApplyDeferred)
                    .chain()
                    .in_set(StartPhase::Download),
                (start_publish, ApplyDeferred)
                    .chain()
                    .in_set(StartPhase::Publish),
                start_handoff.in_set(StartPhase::Handoff),
            ),
        );
    }
}

fn start_inspect(
    pending: Query<(Entity, &InspectStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let nonblocking = step.0;
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                SignalChecked::try_from(()).map(|value| value.0)?;
                let Some(lease) =
                    AcquiredUpdateLock::try_from((installation.root.clone(), nonblocking))?.0
                else {
                    return Ok(None);
                };
                let preferences = LoadedPreferences::try_from(installation.root)?.0;
                Ok(Some((preferences, Arc::new(lease))))
            }))
            .0,
        );
        break;
    }
}

fn start_save(
    pending: Query<(Entity, &SaveStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let preferences = step.0.clone();
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                SavedPreferences::try_from((installation.root, preferences))?;
                Ok(())
            }))
            .0,
        );
        break;
    }
}

fn start_check(
    pending: Query<(Entity, &CheckStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let channel = step.0;
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                Ok(CheckedReleaseManifest::try_from((installation, channel))?.0)
            }))
            .0,
        );
        break;
    }
}

fn start_download(
    pending: Query<(Entity, &DownloadStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let version = step.version.clone();
        let download = step.download.clone();
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                Ok(DownloadedRelease::try_from((installation, version, download))?.0)
            }))
            .0,
        );
        break;
    }
}

fn start_publish(
    pending: Query<(Entity, &PublishStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let verified = step.0.clone();
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                Ok(PublishedRelease::try_from((installation, verified))?.0)
            }))
            .0,
        );
        break;
    }
}

fn start_handoff(
    pending: Query<(Entity, &HandoffStep, &ChildOf, &Attempt), Without<Busy>>,
    installations: Query<(&Installation, Option<&Lease>), Without<CliOutcome>>,
    running: Query<Entity, (With<Attempt>, With<Busy>)>,
    mut commands: Commands,
) {
    if !running.is_empty() {
        return;
    }
    for (entity, step, parent, attempt) in &pending {
        let Ok((installation, lease)) = installations.get(parent.parent()) else {
            continue;
        };
        let installation = installation.clone();
        let lease = lease.map(|lease| lease.0.clone());
        let published = step.0.clone();
        commands.entity(entity).insert(
            SpawnedRunning::from((attempt.0, lease, move || {
                Ok(HandedOffRelease::try_from((installation, published))?.0)
            }))
            .0,
        );
        break;
    }
}

fn receive_inspect(
    running: Query<(Entity, &Running<Option<(Preferences, Arc<Guard>)>>)>,
    mut ok: MessageWriter<Inspected>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(outcome)) => {
                ok.write(Inspected {
                    entity,
                    attempt: running.attempt,
                    outcome,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}

fn receive_save(
    running: Query<(Entity, &Running<()>)>,
    mut ok: MessageWriter<Saved>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(())) => {
                ok.write(Saved {
                    entity,
                    attempt: running.attempt,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}

fn receive_check(
    running: Query<(Entity, &Running<Manifest>)>,
    mut ok: MessageWriter<CheckedManifest>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(manifest)) => {
                ok.write(CheckedManifest {
                    entity,
                    attempt: running.attempt,
                    manifest,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}

fn receive_download(
    running: Query<(Entity, &Running<Verified>)>,
    mut ok: MessageWriter<Downloaded>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(verified)) => {
                ok.write(Downloaded {
                    entity,
                    attempt: running.attempt,
                    verified,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}

fn receive_publish(
    running: Query<(Entity, &Running<Published>)>,
    mut ok: MessageWriter<PublishedArtifact>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(published)) => {
                ok.write(PublishedArtifact {
                    entity,
                    attempt: running.attempt,
                    published,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}

fn receive_handoff(
    running: Query<(Entity, &Running<u8>)>,
    mut ok: MessageWriter<HandedOffProcess>,
    mut failed: MessageWriter<StepFailed>,
) {
    for (entity, running) in &running {
        match super::RunningOutcome::from(running).0 {
            Some(Ok(code)) => {
                ok.write(HandedOffProcess {
                    entity,
                    attempt: running.attempt,
                    code,
                });
            }
            Some(Err(error)) => {
                failed.write(StepFailed {
                    entity,
                    attempt: running.attempt,
                    error,
                });
            }
            None => {}
        }
    }
}
