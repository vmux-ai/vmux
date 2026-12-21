use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::{
    ActiveInstallations, ActiveRunning, Attempt, CheckStep, CheckedManifest, DownloadStep,
    Downloaded, HandedOffProcess, HandoffStep, InspectRunning, InspectStep, Inspected, Manifest,
    PublishStep, PublishedArtifact, Running, SaveStep, Saved, Step, StepFailed,
};
use crate::driver::update::{Published, Verified};
use crate::signals::SignalDriver;

pub(super) struct WorkersPlugin;

impl bevy_app::Plugin for WorkersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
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
                start_inspect,
                ApplyDeferred,
                start_save,
                ApplyDeferred,
                start_check,
                ApplyDeferred,
                start_download,
                ApplyDeferred,
                start_publish,
                ApplyDeferred,
                start_handoff,
            )
                .chain()
                .in_set(Step::Start),
        );
    }
}

fn start_inspect(
    pending: Query<(Entity, &InspectStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                let Some(lease) =
                    crate::driver::update::InstallationOps(&installation).lock(nonblocking)?
                else {
                    return Ok(None);
                };
                let lease = Arc::new(lease);
                let preferences = crate::driver::update::InstallationOps(&installation).load()?;
                Ok(Some((preferences, lease)))
            }));
        break;
    }
}

fn start_save(
    pending: Query<(Entity, &SaveStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                crate::driver::update::InstallationOps(&installation).save(&preferences)
            }));
        break;
    }
}

fn start_check(
    pending: Query<(Entity, &CheckStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                crate::driver::update::InstallationOps(&installation).check(channel)
            }));
        break;
    }
}

fn start_download(
    pending: Query<(Entity, &DownloadStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                crate::driver::update::InstallationOps(&installation).download(&version, &download)
            }));
        break;
    }
}

fn start_publish(
    pending: Query<(Entity, &PublishStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                crate::driver::update::InstallationOps(&installation).publish(&verified)
            }));
        break;
    }
}

fn start_handoff(
    pending: Query<(Entity, &HandoffStep, &ChildOf, &Attempt), Without<ActiveRunning>>,
    installations: ActiveInstallations,
    running: Query<Entity, With<ActiveRunning>>,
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
        commands
            .entity(entity)
            .insert(Running::spawn(attempt.0, lease, move || {
                SignalDriver::check()?;
                crate::driver::update::InstallationOps(&installation).handoff(&published)
            }));
        break;
    }
}

fn receive_inspect(
    running: InspectRunning,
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
