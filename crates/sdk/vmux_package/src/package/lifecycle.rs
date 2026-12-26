use super::Before;
use super::Binaries;
use super::CertificateDirectory;
use super::CleanupPhase;
use super::DecideStep;
use super::Desktop;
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
use super::queries::ArtifactResults;
use super::queries::Lifetimes;
use super::queries::Outcomes;
use super::state::Arguments;
use super::state::Failed;
use super::state::Io;
use super::state::Optional;
use super::state::Owner;
use super::state::Phase;
use crate::publication;
use bevy_app::App;
use bevy_app::PreUpdate;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_dx::Attempt;
use vmux_dx::Completion;
use vmux_dx::debug::jobs::{Flight, FlightPending};
use vmux_dx::execution::Failure;
use vmux_dx::steps::ProducedArtifacts;
use vmux_dx::storage_runtime::jobs::ToolOutput;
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
    outputs: Query<super::queries::ReplyRow<ToolOutput>, With<super::state::Received>>,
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
                Failure::status(output.0.status)
            } else {
                Failure::status(output.0.status).context(trimmed)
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
        if vmux_dx::platform::SignalPending::from(()).0.is_none()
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
            commands.entity(entity).insert(Failed(Failure::interrupted(
                vmux_dx::platform::SignalPending::from(()).0.unwrap_or(15),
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

#[derive(bevy_ecs::system::SystemParam)]
struct Waiting<'w, 's> {
    observations: Query<'w, 's, &'static Observation>,
    processes: vmux_dx::process_observation::Facts<'w, 's>,
    publications: Query<'w, 's, &'static Published>,
    published: Query<'w, 's, (), With<publication::Drained>>,
    guards: Query<
        'w,
        's,
        (
            &'static KeychainScope,
            &'static CleanupPhase,
            Has<ReleaseKeychain>,
        ),
    >,
    flights: Query<'w, 's, (&'static Witness, &'static Flight)>,
}

impl Waiting<'_, '_> {
    fn pending(&self, entity: Entity) -> bool {
        if self
            .observations
            .get(entity)
            .is_ok_and(|observation| !self.processes.drained(observation.0))
        {
            return true;
        }
        if self
            .publications
            .get(entity)
            .is_ok_and(|publication| !self.published.contains(publication.0))
        {
            return true;
        }
        if self.guards.iter().any(|(scope, phase, released)| {
            scope.owner == entity && released && *phase != CleanupPhase::Done
        }) {
            return true;
        }
        self.flights
            .iter()
            .any(|(witness, flight)| witness.owner == entity && FlightPending::from(flight).0)
    }
}

fn wake(
    requests: Query<
        Entity,
        (
            With<Scope>,
            Without<Failed>,
            Without<super::state::Complete>,
        ),
    >,
    waiting: Waiting,
    io: Query<(&Owner, &OperationState), With<Io>>,
    wake: Res<JobWake>,
) {
    for entity in &requests {
        if waiting.pending(entity) {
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
        (Entity, &Scope, Option<&Failed>),
        Or<(With<Failed>, With<super::state::Complete>)>,
    >,
    outcomes: Outcomes,
    artifacts: ArtifactResults,
    lifetimes: Lifetimes,
    wake: Res<JobWake>,
    mut completions: MessageWriter<Completion>,
    mut commands: Commands,
) {
    let ArtifactResults {
        published,
        publications,
        destinations,
        ..
    } = artifacts;
    for (entity, scope, error) in &requests {
        if !lifetimes.drained(entity, outcomes.desktops.contains(entity)) {
            continue;
        }
        if published
            .get(entity)
            .is_ok_and(|published| !publications.contains(published.0))
        {
            continue;
        };
        let mut artifacts = Vec::new();
        if let Ok(publication) = published.get(entity) {
            for (parent, destination) in &destinations {
                if parent.parent() == publication.0 {
                    artifacts.push(destination.0.clone());
                }
            }
        }
        let mut remaining = false;
        for (child, parent) in &lifetimes.rows {
            if parent.parent() == entity
                && !published
                    .get(entity)
                    .is_ok_and(|publication| publication.0 == child)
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
        if let Ok(publication) = published.get(entity) {
            commands.entity(publication.0).despawn();
        }
        let result = outcomes.result(entity, error);
        if result.is_ok() && outcomes.desktops.contains(entity) {
            commands.entity(entity).insert(ProducedArtifacts(artifacts));
        }
        completions.write(Completion {
            entity,
            context: scope.context,
            attempt: scope.attempt,
            result,
        });
        if let Some(guard) = outcomes.keys.entity(entity) {
            commands.entity(guard).despawn();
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
