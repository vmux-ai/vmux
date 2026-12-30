use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};

use super::jobs::{
    AcquiredLock, CleanupFlight, CleanupQueue, Flight, FlightPending, PendingReap, PendingValue,
    ProcessValue, TemporaryValue,
};
use super::queries::Facts;
use super::state::{After, CleanupWitness, OutputsDropped, Reaping, Released, Sent, Submitted};
use super::{Admitted, Complete, Failed, Io, Lease, Queued, Root, Stage, Work};
use crate::Completion;
use crate::execution::Failure;

pub(super) struct DrainPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ReleasePhase {
    Reap,
    Finish,
}

impl bevy_app::Plugin for DrainPlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<CleanupQueue>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Debug cleanup queue"), CleanupQueue::default()));
        }
        app.add_systems(Update, (admit, ApplyDeferred).chain().in_set(Stage::Admit))
            .configure_sets(
                Update,
                (ReleasePhase::Reap, ReleasePhase::Finish)
                    .chain()
                    .in_set(Stage::Release),
            )
            .add_systems(
                Update,
                (release, receive_cleanups, reap, collect_reaped)
                    .chain()
                    .in_set(ReleasePhase::Reap),
            )
            .add_systems(
                Update,
                (released, forget_cleanups, finish)
                    .chain()
                    .in_set(ReleasePhase::Finish),
            );
    }
}

fn admit(
    pending: Query<
        (Entity, &ChildOf, Option<&After>),
        (
            With<Io>,
            With<Queued>,
            Without<Submitted>,
            Without<Admitted>,
        ),
    >,
    active: Query<&OperationState, With<Io>>,
    owners: Query<(Option<&Failed>, Option<&Complete>), With<Work>>,
    states: Query<&OperationState>,
    facts: Facts,
    mut commands: Commands,
) {
    if active.iter().any(|state| *state == OperationState::Running) {
        return;
    }
    for (entity, parent, predecessor) in &pending {
        let Ok((failed, complete)) = owners.get(parent.parent()) else {
            continue;
        };
        if !facts.live(parent.parent()) || failed.is_some() || complete.is_some() {
            continue;
        }
        if predecessor
            .and_then(|previous| previous.0)
            .is_some_and(|previous| {
                !states
                    .get(previous)
                    .is_ok_and(|state| *state == OperationState::Succeeded)
            })
        {
            continue;
        }
        commands
            .entity(entity)
            .insert((Admitted, OperationState::Running));
        break;
    }
}

fn release(
    requests: Query<
        Entity,
        (
            With<Work>,
            Without<Released>,
            Or<(With<Complete>, With<Failed>)>,
        ),
    >,
    roots: Query<&Root>,
    results: Query<(Entity, &ChildOf), With<Io>>,
    flights: Query<(&Root, &Flight)>,
    dropped: Query<(), With<OutputsDropped>>,
    mut commands: Commands,
) {
    for entity in &requests {
        if dropped.contains(entity) {
            continue;
        };
        let Ok(owner) = roots.get(entity) else {
            continue;
        };
        if flights
            .iter()
            .any(|(root, flight)| root.0 == owner.0 && FlightPending::from(flight).0)
        {
            continue;
        }
        commands.entity(entity).remove::<Lease>();
        for (result, parent) in &results {
            if parent.parent() == entity {
                commands
                    .entity(result)
                    .remove::<(TemporaryValue, ProcessValue, PendingValue, AcquiredLock)>();
            }
        }
        commands.entity(entity).insert(OutputsDropped);
    }
}

fn receive_cleanups(cleanup: Single<&CleanupQueue>, mut commands: Commands) {
    while let Some((entity, data)) = cleanup.receiver.try_recv() {
        if let Ok(mut witness) = commands.get_entity(entity) {
            witness.insert(PendingReap::new(data));
        } else {
            commands.spawn((
                Root(data.retained.route.root),
                Flight(data.retained.io.clone()),
                CleanupFlight(data.retained.route.flight.clone()),
                CleanupWitness,
                PendingReap::new(data),
            ));
        }
    }
}

fn reap(
    runtime: Res<vmux_job::blocking::BlockingRuntime>,
    wake: Res<JobWake>,
    pending: Query<(Entity, &PendingReap), Without<Reaping>>,
    mut commands: Commands,
) {
    for (entity, request) in &pending {
        let state = request.data.clone();
        if let Ok(task) = runtime.try_spawn(
            vmux_job::blocking::Lane::Process,
            Some(wake.0.clone()),
            move || {
                let data = state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                drop(data);
            },
        ) {
            commands.entity(entity).insert(Reaping(task));
        }
    }
}

fn collect_reaped(mut tasks: Query<(Entity, &mut Reaping)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        if task.0.poll().is_some() {
            commands.entity(entity).remove::<(Reaping, PendingReap)>();
        }
    }
}

fn released(
    requests: Query<
        Entity,
        (
            With<Work>,
            Without<Released>,
            Or<(With<Complete>, With<Failed>)>,
        ),
    >,
    dropped: Query<&Root, With<OutputsDropped>>,
    flights: Query<(&Root, &Flight)>,
    cleanups: Query<(&Root, &CleanupFlight)>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Ok(owner) = dropped.get(entity) else {
            continue;
        };
        if flights
            .iter()
            .any(|(root, flight)| root.0 == owner.0 && FlightPending::from(flight).0)
            || cleanups
                .iter()
                .any(|(root, flight)| root.0 == owner.0 && FlightPending::from(flight).0)
        {
            continue;
        }
        commands.entity(entity).insert(Released);
    }
}

fn forget_cleanups(
    witnesses: Query<
        (Entity, &Flight, &CleanupFlight),
        (With<CleanupWitness>, Without<PendingReap>, Without<Reaping>),
    >,
    mut commands: Commands,
) {
    for (entity, io, output) in &witnesses {
        if !FlightPending::from(io).0 && !FlightPending::from(output).0 {
            commands.entity(entity).despawn();
        }
    }
}

fn finish(
    requests: Query<
        (Entity, &super::Captured, Option<&Complete>, Option<&Failed>),
        (With<Work>, With<Released>, Without<Sent>),
    >,
    ownership: Query<(Option<&ChildOf>, Option<&Root>, Option<&crate::Attempt>)>,
    flights: Query<(&Root, &Flight)>,
    mut completions: MessageWriter<Completion>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, captured, complete, failed) in &requests {
        if complete.is_none() && failed.is_none() {
            continue;
        }
        if flights
            .iter()
            .any(|(root, flight)| root.0 == captured.root && FlightPending::from(flight).0)
        {
            continue;
        }
        let current = ownership.get(entity).is_ok_and(|(parent, root, attempt)| {
            parent.is_some_and(|parent| parent.parent() == captured.root)
                && root.is_some_and(|root| root.0 == captured.root)
                && attempt.is_some_and(|attempt| attempt.0 == captured.attempt)
        });
        let result = match failed {
            Some(failed) => Err(failed.0.clone()),
            None if current => Ok(()),
            None => Err(Failure::message("Development step ownership changed")),
        };
        completions.write(Completion {
            entity,
            context: captured.root,
            attempt: captured.attempt,
            result,
        });
        commands.entity(entity).insert(Sent);
        wake.0.wake_by_ref();
    }
}
