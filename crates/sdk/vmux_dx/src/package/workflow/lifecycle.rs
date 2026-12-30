use super::state::Purpose;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::Before;
use super::Binaries;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
use super::GuardRef;
use super::Keychain;
use super::KeychainScope;
use super::Observation;
use super::Password;
use super::Published;
use super::ReleaseKeychain;
use super::Requested;
use super::Scope;
use super::SigningDirectory;
use super::Stage;
use super::Staging;
use super::Verify;
use super::Web;
use super::Witness;
use super::state::Arguments;
use super::state::Failed;
use super::state::Io;
use super::state::Optional;
use super::state::Owner;
use super::state::Phase;
use super::state::RecoveryFailure;
use crate::Attempt;
use crate::Completion;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::package::publication;
use crate::process_observation;
use crate::steps::ProducedArtifacts;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_app::App;
use bevy_app::PreUpdate;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::sync::atomic::Ordering;
use vmux_ecs::JobWake;
use vmux_ecs::OperationState;

pub(super) struct LifecyclePlugin;

impl bevy_app::Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(accept::<Binaries>)
            .add_observer(accept::<Web>)
            .add_observer(accept::<Before>)
            .add_observer(accept::<Desktop>)
            .add_observer(accept::<Verify>)
            .add_observer(wake_on_io)
            .add_systems(PreUpdate, cancel)
            .add_systems(
                Update,
                (cancel, check_outputs).chain().in_set(DecideStep::Start),
            )
            .add_systems(Update, wake.in_set(DecideStep::End))
            .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

fn wake_on_io(_: On<Add<Io>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn accept<T: Component + Clone>(
    event: On<Requested<T>>,
    existing: Query<(), With<Scope>>,
    mut commands: Commands,
) {
    if existing.contains(event.entity) {
        return;
    }
    commands.entity(event.entity).remove::<Arguments>();
    commands.entity(event.entity).insert((
        Scope {
            context: event.context,
            attempt: event.attempt,
        },
        Phase::Start,
        event.input.clone(),
    ));
}

fn check_outputs(
    outputs: Query<(Entity, &Owner, &Purpose, &ToolOutput), With<super::state::Received>>,
    failures: Query<(), With<Failed>>,
    optional: Query<(), With<Optional>>,
    mut commands: Commands,
) {
    for (entity, owner, _, output) in &outputs {
        if !output.0.status.success() && !optional.contains(entity) && !failures.contains(owner.0) {
            let stderr = String::from_utf8_lossy(&output.0.stderr);
            let detail = if stderr.trim().is_empty() {
                String::from_utf8_lossy(&output.0.stdout)
            } else {
                stderr
            };
            let trimmed = detail.trim();
            let failure = if trimmed.is_empty() {
                Failure::from(output.0.status)
            } else {
                Failure::from((Failure::from(output.0.status), trimmed))
            };
            commands.entity(owner.0).insert(Failed(failure));
        }
    }
}

fn cancel(
    requests: Query<(Entity, &Scope, Option<&ChildOf>)>,
    failures: Query<(), With<Failed>>,
    owners: Query<&Attempt>,
    states: Query<&OperationState>,
    io: Query<(Entity, &Owner), With<Io>>,
    mut commands: Commands,
) {
    for (entity, scope, parent) in &requests {
        if crate::platform::SignalPending::from(()).0.is_none()
            && parent.is_some_and(|parent| parent.parent() == scope.context)
            && owners
                .get(entity)
                .is_ok_and(|attempt| attempt.0 == scope.attempt)
            && states
                .get(scope.context)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            continue;
        };
        if !failures.contains(entity) {
            commands.entity(entity).insert(Failed(Failure::from(
                crate::platform::SignalPending::from(()).0.unwrap_or(15),
            )));
        }
        for (child, owner) in &io {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
    for (child, owner) in &io {
        if !requests.contains(owner.0) {
            commands.entity(child).insert(OperationState::Canceled);
        }
    }
}

fn wake(
    requests: Query<
        (Entity, Option<&Observation>, Option<&Published>),
        (
            With<Scope>,
            Without<Failed>,
            Without<super::state::Complete>,
        ),
    >,
    processes: Query<(), With<process_observation::Drained>>,
    published: Query<(), With<publication::Drained>>,
    guards: Query<(&KeychainScope, &CleanupPhase, Has<ReleaseKeychain>)>,
    flights: Query<(&Witness, &Flight)>,
    io: Query<(&Owner, &OperationState), With<Io>>,
    wake: Res<JobWake>,
) {
    for (entity, observation, publication) in &requests {
        if observation.is_some_and(|observation| !processes.contains(observation.0))
            || publication.is_some_and(|publication| !published.contains(publication.0))
            || guards.iter().any(|(scope, phase, released)| {
                scope.owner == entity && released && *phase != CleanupPhase::Done
            })
            || flights
                .iter()
                .any(|(witness, flight)| witness.owner == entity && FlightPending::from(flight).0)
        {
            continue;
        }
        if !io
            .iter()
            .any(|(owner, state)| owner.0 == entity && *state == OperationState::Running)
        {
            wake.0.wake_by_ref();
        }
    }
}

fn finish(
    requests: Query<
        (
            Entity,
            &Scope,
            Option<&Failed>,
            Option<&Published>,
            Has<Desktop>,
            Option<&Observation>,
            Option<&CleanupPhase>,
            Option<&RecoveryFailure>,
            Option<&GuardRef>,
        ),
        Or<(With<Failed>, With<super::state::Complete>)>,
    >,
    related: Query<(
        Has<publication::Drained>,
        Has<process_observation::Drained>,
        Option<&SigningDirectory>,
    )>,
    destinations: Query<(&ChildOf, &publication::Destination), With<vmux_ecs::Ready>>,
    children: Query<(Entity, Option<&ChildOf>, Option<&Owner>, Option<&Flight>)>,
    wake: Res<JobWake>,
    mut completions: MessageWriter<Completion>,
    mut commands: Commands,
) {
    for (entity, scope, error, published, desktop, observation, cleanup, recovery, guard_ref) in
        &requests
    {
        if children.iter().any(|(_, _, owner, flight)| {
            owner.is_some_and(|owner| owner.0 == entity)
                && flight.is_some_and(|flight| FlightPending::from(flight).0)
        }) {
            continue;
        }
        if observation.is_some_and(|observation| {
            !related
                .get(observation.0)
                .is_ok_and(|(_, drained, _)| drained)
        }) {
            continue;
        }
        if desktop && !cleanup.is_some_and(|phase| *phase == CleanupPhase::Done) {
            continue;
        }
        if published.is_some_and(|published| {
            !related
                .get(published.0)
                .is_ok_and(|(drained, _, _)| drained)
        }) {
            continue;
        };
        let mut artifacts = Vec::new();
        if let Some(publication) = published {
            for (parent, destination) in &destinations {
                if parent.parent() == publication.0 {
                    artifacts.push(destination.0.clone());
                }
            }
        }
        let mut remaining = false;
        for (child, parent, _, _) in &children {
            if parent.is_some_and(|parent| parent.parent() == entity)
                && !published.is_some_and(|publication| publication.0 == child)
            {
                commands.entity(child).despawn();
                remaining = true;
            }
        }
        if remaining {
            commands.entity(entity).remove::<Observation>();
            wake.0.wake_by_ref();
            continue;
        };
        if let Some(publication) = published {
            commands.entity(publication.0).despawn();
        }
        let result = if let Some(error) = error {
            if let Some(recovery) = recovery {
                let path = match guard_ref
                    .and_then(|reference| related.get(reference.0).ok())
                    .and_then(|(_, _, directory)| directory)
                {
                    Some(directory) => {
                        Arc::<AtomicBool>::from(directory.0.as_ref())
                            .store(true, Ordering::Release);
                        directory.0.path.display().to_string()
                    }
                    None => String::new(),
                };
                Err(Failure::from((
                    error.0.clone(),
                    format!("Keychain cleanup failed: {}; retained {}", recovery.0, path).as_str(),
                )))
            } else {
                Err(error.0.clone())
            }
        } else {
            Ok(())
        };
        if result.is_ok() && desktop {
            commands.entity(entity).insert(ProducedArtifacts(artifacts));
        }
        completions.write(Completion {
            entity,
            context: scope.context,
            attempt: scope.attempt,
            result,
        });
        if let Some(guard) = guard_ref {
            commands.entity(guard.0).despawn();
        }
        commands.entity(entity).remove::<(
            Scope,
            Arguments,
            Staging,
            SigningDirectory,
            CertificateDirectory,
            Password,
            Keychain,
        )>();
        wake.0.wake_by_ref();
    }
}
