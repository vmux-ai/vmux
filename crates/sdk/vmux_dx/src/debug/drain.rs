use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, OperationState};

use super::jobs::{
    AcquiredLock, CleanupFlight, CleanupQueue, Flight, FlightPending, PendingValue, ProcessValue,
    ReapRequest, TemporaryValue,
};
use super::queries::Scope;
use super::state::{After, CleanupWitness, OutputsDropped, Reaping, Released, Sent, Submitted};
use super::{Admitted, Complete, Failed, Io, Lease, Queued, Request, Root, Stage};
use crate::Completion;
use crate::execution::Failure;

pub(super) struct DrainPlugin;

impl bevy_app::Plugin for DrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (admit, ApplyDeferred).chain().in_set(Stage::Admit))
            .add_systems(
                Update,
                (
                    release,
                    receive_cleanups,
                    reap,
                    collect_reaped,
                    released,
                    forget_cleanups,
                    finish,
                )
                    .chain()
                    .in_set(Stage::Release),
            );
    }
}

#[derive(SystemParam)]
struct Readiness<'w, 's> {
    active: Query<'w, 's, &'static OperationState, With<Io>>,
    owners: Query<'w, 's, (Option<&'static Failed>, Option<&'static Complete>), With<Request>>,
    states: Query<'w, 's, &'static OperationState>,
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
    readiness: Readiness,
    scope: Scope,
    mut commands: Commands,
) {
    if readiness
        .active
        .iter()
        .any(|state| *state == OperationState::Running)
    {
        return;
    }
    for (entity, parent, predecessor) in &pending {
        let Ok((failed, complete)) = readiness.owners.get(parent.parent()) else {
            continue;
        };
        if !scope.live(parent.parent()) || failed.is_some() || complete.is_some() {
            continue;
        }
        if predecessor.is_some_and(|previous| {
            !readiness
                .states
                .get(previous.0)
                .is_ok_and(|state| *state == OperationState::Succeeded)
        }) {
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
            With<Request>,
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

fn receive_cleanups(cleanup: Res<CleanupQueue>, mut commands: Commands) {
    while let Some((entity, data)) = cleanup.receiver.try_recv() {
        if let Ok(mut witness) = commands.get_entity(entity) {
            witness.insert(ReapRequest::new(data));
        } else {
            commands.spawn((
                Root(data.retained.route.root),
                Flight(data.retained.io.clone()),
                CleanupFlight(data.retained.route.flight.clone()),
                CleanupWitness,
                ReapRequest::new(data),
            ));
        }
    }
}

fn reap(
    runtime: Res<vmux_job::blocking::BlockingRuntime>,
    wake: Res<JobWake>,
    pending: Query<(Entity, &ReapRequest), Without<Reaping>>,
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
            commands.entity(entity).remove::<(Reaping, ReapRequest)>();
        }
    }
}

fn released(
    requests: Query<
        Entity,
        (
            With<Request>,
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
        (With<CleanupWitness>, Without<ReapRequest>, Without<Reaping>),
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
        (With<Request>, With<Released>, Without<Sent>),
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
