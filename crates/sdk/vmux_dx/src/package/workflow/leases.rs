use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::CleanupPhase;
use super::DecideStep;
use super::GuardIo;
use super::Keychain;
use super::KeychainScope;
use super::OriginalKeychain;
use super::ReleaseKeychain;
use super::Scope;
use super::SigningDirectory;
use super::Witness;
use super::state::Failed;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::RecoveryFailure;
use super::state::Submitted;
use crate::debug::jobs::{Flight, FlightPending, Guard};
use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::package::storage::package_jobs::CleanupCapture;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::OperationBundle;
use vmux_ecs::OperationState;
use vmux_ecs::Order;
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, Lane,
};

pub(super) struct LeasesPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LeasePhase {
    Cleanup,
    Retire,
}

impl bevy_app::Plugin for LeasesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<CleanupOutcome>::default())
            .configure_sets(
                Update,
                (LeasePhase::Cleanup, LeasePhase::Retire)
                    .chain()
                    .in_set(DecideStep::Leases),
            )
            .add_systems(
                Update,
                (collect_guards, cleanup_guards, submit_guards)
                    .chain()
                    .in_set(LeasePhase::Cleanup),
            )
            .add_systems(
                Update,
                (retire_guards, forget_witnesses)
                    .chain()
                    .in_set(LeasePhase::Retire),
            );
    }
}

#[derive(Component)]
struct GuardParent(Entity);

#[derive(Component)]
struct CleanupOutcome {
    result: Result<Output, Failure>,
    _guard: Arc<Guard>,
}

fn collect_guards(
    results: Query<
        (
            Entity,
            &GuardIo,
            &ChildOf,
            &GuardParent,
            Option<&CleanupOutcome>,
            Option<&BlockingTaskFailed<CleanupOutcome>>,
        ),
        (
            Or<(
                With<CleanupOutcome>,
                With<BlockingTaskFailed<CleanupOutcome>>,
            )>,
            Without<Received>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, guard, parent, submitted_parent, outcome, failed) in &results {
        if parent.parent() != guard.0 || submitted_parent.0 != parent.parent() {
            continue;
        };
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        let failure = match result {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(Failure::status(output.status)),
            Err(error) => Some(error),
        };
        if let Some(error) = failure {
            commands.entity(guard.0).insert(RecoveryFailure(error));
        }
        commands
            .entity(entity)
            .insert(Received)
            .try_remove::<(CleanupOutcome, BlockingTaskFailed<CleanupOutcome>)>();
    }
}

fn cleanup_guards(
    mut guards: Query<(
        Entity,
        &KeychainScope,
        &mut CleanupPhase,
        Has<ReleaseKeychain>,
    )>,
    scopes: Query<&Scope, Without<Failed>>,
    states: Query<&OperationState>,
    flights: Query<(&Witness, &Flight)>,
    originals: Query<(&OriginalKeychain, &Order, &ChildOf)>,
    keys: Query<&Keychain>,
    replies: Query<(&GuardIo, &Purpose), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase, released) in &mut guards {
        let live = scopes
            .get(scope.owner)
            .is_ok_and(|owner| owner.context == scope.context && owner.attempt == scope.attempt)
            && states
                .get(scope.context)
                .is_ok_and(|state| *state == OperationState::Running)
            && crate::platform::SignalPending::from(()).0.is_none();
        if *phase == CleanupPhase::Start && live && !released {
            continue;
        };
        if flights
            .iter()
            .any(|(witness, flight)| witness.owner == scope.owner && FlightPending::from(flight).0)
        {
            continue;
        };
        let arguments = match *phase {
            CleanupPhase::Start => {
                let mut values = Vec::new();
                for (path, order, parent) in &originals {
                    if parent.parent() == entity {
                        values.push((order.0, path.0.clone()));
                    }
                }
                values.sort_by_key(|(order, _)| *order);
                let mut arguments = vec![
                    "list-keychains".into(),
                    "-d".into(),
                    "user".into(),
                    "-s".into(),
                ];
                for (_, path) in values {
                    arguments.push(path);
                }
                *phase = CleanupPhase::Restore;
                Some((Purpose::new(PurposeKind::Restore), arguments))
            }
            CleanupPhase::Restore => {
                if !replies.iter().any(|(guard, purpose)| {
                    guard.0 == entity
                        && (purpose.kind == PurposeKind::Restore && purpose.entity.is_none())
                }) {
                    continue;
                };
                if let Ok(path) = keys.get(entity) {
                    *phase = CleanupPhase::Delete;
                    Some((
                        Purpose::new(PurposeKind::Delete),
                        vec!["delete-keychain".into(), path.0.clone().into_os_string()],
                    ))
                } else {
                    *phase = CleanupPhase::Done;
                    None
                }
            }
            CleanupPhase::Delete => {
                if replies.iter().any(|(guard, purpose)| {
                    guard.0 == entity
                        && (purpose.kind == PurposeKind::Delete && purpose.entity.is_none())
                }) {
                    *phase = CleanupPhase::Done
                };
                None
            }
            CleanupPhase::Done => None,
        };
        if let Some((purpose, arguments)) = arguments {
            commands.spawn((
                OperationBundle::named("dx.keychain.cleanup"),
                GuardIo(entity),
                purpose,
                CleanupCapture {
                    environment: scope.environment.clone(),
                    directory: scope.directory.clone(),
                    arguments,
                },
                ChildOf(entity),
            ));
        }
    }
}

fn submit_guards(
    queued: Query<
        (Entity, &GuardIo, &ChildOf, &CleanupCapture),
        (
            Without<Submitted>,
            Without<BlockingTaskRunning<CleanupOutcome>>,
        ),
    >,
    guards: Query<&KeychainScope>,
    temporary: Query<&SigningDirectory>,
    wake: Res<JobWake>,
    runtime: Res<BlockingRuntime>,
    mut commands: Commands,
) {
    for (entity, guard, parent, job) in &queued {
        let Ok(scope) = guards.get(guard.0) else {
            continue;
        };
        let temporary = temporary
            .get(guard.0)
            .ok()
            .map(|directory| directory.0.clone())
            .into_iter()
            .collect();
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let task_guard = Arc::new(Guard::new(
            scope.lease.clone(),
            temporary,
            complete,
            wake.0.clone(),
            None,
        ));
        let job = job.clone();
        if !BlockingTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| CleanupOutcome {
                result: Payload::<Output>::try_from((job, cancel)).map(|value| value.0),
                _guard: task_guard,
            },
        ))
        .0
        {
            continue;
        }
        commands.spawn((
            Witness {
                owner: scope.owner,
                context: scope.context,
            },
            crate::PendingDrain {
                context: scope.context,
            },
            flight.clone(),
            Name::new("Signing cleanup IO"),
            vmux_ecs::CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            GuardParent(parent.parent()),
            flight,
            OperationState::Running,
        ));
    }
}

fn retire_guards(
    guards: Query<(
        Entity,
        &KeychainScope,
        &CleanupPhase,
        Option<&RecoveryFailure>,
        Option<&SigningDirectory>,
    )>,
    scopes: Query<(), With<Scope>>,
    completed: Query<(), With<crate::Completed>>,
    states: Query<&OperationState>,
    flights: Query<(&Witness, &Flight)>,
    mut commands: Commands,
) {
    for (entity, scope, phase, failure, directory) in &guards {
        if *phase != CleanupPhase::Done
            || scopes.contains(scope.owner)
            || flights.iter().any(|(witness, flight)| {
                witness.owner == scope.owner && FlightPending::from(flight).0
            })
        {
            continue;
        };
        if !completed.contains(scope.owner) {
            let mut error = "Development step owner disappeared".to_owned();
            if let Some(failure) = failure {
                let path = directory
                    .map(|directory| {
                        Arc::<AtomicBool>::from(directory.0.as_ref())
                            .store(true, Ordering::Release);
                        directory.0.path().display().to_string()
                    })
                    .unwrap_or_default();
                error = format!(
                    "{error}; keychain cleanup failed: {}; retained {path}",
                    failure.0
                );
            }
            if let Ok(mut owner) = commands.get_entity(scope.owner) {
                owner
                    .remove::<crate::Running>()
                    .insert((crate::Completed, OperationState::Failed));
            }
            if let Ok(state) = states.get(scope.context) {
                if *state != OperationState::Canceled {
                    commands
                        .entity(scope.context)
                        .insert(OperationState::Failed);
                }
                commands
                    .entity(scope.context)
                    .insert(crate::Retirement(Failure::message(error)));
            }
        }
        commands.entity(entity).despawn();
    }
}

fn forget_witnesses(
    witnesses: Query<(Entity, &Witness, &Flight)>,
    scopes: Query<(), With<Scope>>,
    completed: Query<(), With<crate::Completed>>,
    guards: Query<&KeychainScope>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, witness, flight) in &witnesses {
        if FlightPending::from(flight).0 {
            continue;
        };
        if !scopes.contains(witness.owner)
            && !completed.contains(witness.owner)
            && !guards.iter().any(|guard| guard.owner == witness.owner)
        {
            if let Ok(state) = states.get(witness.context) {
                if *state != OperationState::Canceled {
                    commands
                        .entity(witness.context)
                        .insert(OperationState::Failed);
                }
                commands
                    .entity(witness.context)
                    .insert(crate::Retirement(Failure::message(
                        "Development step owner disappeared",
                    )));
            }
            if let Ok(mut owner) = commands.get_entity(witness.owner) {
                owner
                    .remove::<crate::Running>()
                    .insert((crate::Completed, OperationState::Failed));
            }
        }
        commands.entity(entity).despawn();
    }
}
