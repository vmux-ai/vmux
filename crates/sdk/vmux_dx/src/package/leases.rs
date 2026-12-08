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
use super::queries::GuardLifetimes;
use super::queries::RetiredGuards;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use super::state::RecoveryFailure;
use super::state::Submitted;
use crate::driver::debug::Flight;
use crate::driver::debug::Task;
use crate::driver::package::CleanupCapture;
use crate::driver::package::Scoped;
use crate::execution::Failure;
use crate::signals::SignalDriver;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::Operation;
use vmux_ecs::OperationState;
use vmux_ecs::Order;
use vmux_job::JobOwner;
use vmux_job::JobOwnerOps;
use vmux_job::JobRequest;
use vmux_job::JobResult;

pub(super) struct LeasesPlugin;

impl bevy_app::Plugin for LeasesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                collect_guards,
                cleanup_guards,
                submit_guards,
                retire_guards,
                forget_witnesses,
            )
                .chain()
                .in_set(DecideStep::Leases),
        );
    }
}

fn collect_guards(results: GuardReplies, mut commands: Commands) {
    for (entity, guard, parent, owner, result) in &results {
        if parent.parent() != guard.0 || !JobOwnerOps(owner).accepts(Some(parent)) {
            continue;
        };
        let result = match &result.0 {
            Ok(report) => report.result.clone(),
            Err(error) => Err(Failure::message(error.clone())),
        };
        let failure = match result {
            Ok(output) if output.0.status.success() => None,
            Ok(output) => Some(Failure::status(output.0.status)),
            Err(error) => Some(error),
        };
        if let Some(error) = failure {
            commands.entity(guard.0).insert(RecoveryFailure(error));
        }
        commands
            .entity(entity)
            .insert(Received)
            .remove::<JobResult<Task<Scoped<CleanupCapture>>>>();
    }
}

fn cleanup_guards(
    mut guards: Query<(
        Entity,
        &KeychainScope,
        &mut CleanupPhase,
        Has<ReleaseKeychain>,
    )>,
    lifetimes: GuardLifetimes,
    originals: Query<(&OriginalKeychain, &Order, &ChildOf)>,
    keys: Query<&Keychain>,
    replies: Query<(&GuardIo, &Purpose), With<Received>>,
    mut commands: Commands,
) {
    let GuardLifetimes {
        scopes,
        states,
        flights,
        ..
    } = lifetimes;
    for (entity, scope, mut phase, released) in &mut guards {
        let live = scopes
            .get(scope.owner)
            .is_ok_and(|owner| owner.context == scope.context && owner.attempt == scope.attempt)
            && states
                .get(scope.context)
                .is_ok_and(|state| *state == OperationState::Running)
            && SignalDriver::pending().is_none();
        if *phase == CleanupPhase::Start && live && !released {
            continue;
        };
        if flights.iter().any(|(witness, flight)| {
            witness.owner == scope.owner && crate::driver::debug::FlightOps(flight).pending()
        }) {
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
                Operation::bundle("dx.keychain.cleanup").unwrap(),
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
    queued: Query<(Entity, &GuardIo, &CleanupCapture), Without<Submitted>>,
    guards: Query<&KeychainScope>,
    temporary: Query<&SigningDirectory>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, guard, job) in &queued {
        let Ok(scope) = guards.get(guard.0) else {
            continue;
        };
        let temporary = temporary
            .get(guard.0)
            .ok()
            .map(|directory| directory.0.clone())
            .into_iter()
            .collect();
        let (task, flight) = Task::new(
            Scoped(job.clone()),
            scope.lease.clone(),
            temporary,
            wake.0.clone(),
        );
        commands.spawn((
            Witness {
                owner: scope.owner,
                context: scope.context,
            },
            flight.clone(),
            Name::new("Signing cleanup IO"),
            vmux_ecs::CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}

fn retire_guards(
    guards: RetiredGuards,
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
                witness.owner == scope.owner && crate::driver::debug::FlightOps(flight).pending()
            })
        {
            continue;
        };
        if !completed.contains(scope.owner) {
            let mut error = "Development step owner disappeared".to_owned();
            if let Some(failure) = failure {
                let path = directory
                    .map(|directory| {
                        directory
                            .0
                            .retention()
                            .store(true, std::sync::atomic::Ordering::Release);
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
        if crate::driver::debug::FlightOps(flight).pending() {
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

type GuardReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GuardIo,
        &'static ChildOf,
        &'static JobOwner<Task<Scoped<CleanupCapture>>>,
        &'static JobResult<Task<Scoped<CleanupCapture>>>,
    ),
    Without<Received>,
>;
