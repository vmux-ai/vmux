use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, Lane,
};

use super::jobs::{
    CleanupFlight, CleanupQueue, CleanupRoute, Flight, Guard, Payload, TemporaryValue,
};
use super::queries::Facts;
use super::state::{CleanupWitness, Optional, Submitted};
use super::{Admitted, Failed, Io, Lease, Owner, Queued, Root, Stage, Work};
use crate::execution::Failure;

pub struct DebugIoJobPlugin<J, V, D, P = Payload<V>>(PhantomData<fn() -> (J, V, D, P)>);

impl<J, V, D, P> Default for DebugIoJobPlugin<J, V, D, P> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<J, V, D, P> Plugin for DebugIoJobPlugin<J, V, D, P>
where
    J: Component + Clone,
    V: Send + Sync + 'static + Clone,
    D: Component + TryFrom<(V, bool), Error = Failure>,
    P: TryFrom<(J, CancelToken, Arc<Guard>), Error = Failure> + Into<Payload<V>> + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<Outcome<J, V>>::default())
            .add_observer(queue::<J>)
            .add_systems(Update, collect::<J, V, D>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J, V, P>.in_set(Stage::Submit));
    }
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

fn queue<J: Component>(added: On<Add<J>>, mut commands: Commands) {
    commands.entity(added.entity).insert(Queued);
}

fn collect<J, V, D>(
    receipts: Query<
        (
            Entity,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
            &SubmittedParent,
            &ChildOf,
            Option<&Optional>,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<D>,
        ),
    >,
    roots: Query<(Entity, &Root, Option<&Failed>), With<Work>>,
    states: Query<&OperationState, Without<Io>>,
    facts: Facts,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + TryFrom<(V, bool), Error = Failure>,
{
    for (entity, outcome, failed_task, submitted_parent, parent, optional) in &receipts {
        let optional = optional.is_some_and(|value| value.0);
        let Ok((request, root, failed)) = roots.get(parent.parent()) else {
            continue;
        };
        if !facts.live(request)
            || submitted_parent.0 != parent.parent()
            || failed.is_some()
            || !states
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed_task) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        let value = match result.and_then(|value| D::try_from((value, optional))) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(request).insert(Failed(error));
                commands
                    .entity(entity)
                    .insert(OperationState::Failed)
                    .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
                continue;
            }
        };
        commands
            .entity(entity)
            .insert((value, OperationState::Succeeded))
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V, P>(
    pending: Query<
        (Entity, &J, &ChildOf),
        (
            With<Io>,
            With<Admitted>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    facts: Facts,
    leases: Query<&Lease>,
    temporary: Query<(&TemporaryValue, &ChildOf)>,
    wake: Res<JobWake>,
    cleanup: Single<&CleanupQueue>,
    runtime: Res<BlockingRuntime>,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    P: TryFrom<(J, CancelToken, Arc<Guard>), Error = Failure> + Into<Payload<V>> + 'static,
{
    for (entity, job, parent) in &pending {
        if !facts.live(parent.parent()) {
            continue;
        }
        let Ok(entry) = facts.requests.get(parent.parent()) else {
            continue;
        };
        let root = entry.0.0;
        let mut current = parent.parent();
        let mut target = None;
        let mut temporary_dirs = Vec::new();
        loop {
            if let Ok(lease) = leases.get(current) {
                target = lease.0.clone();
            }
            for (directory, owner) in &temporary {
                if owner.parent() == current {
                    temporary_dirs.push(directory.0.clone());
                }
            }
            let Ok((req_root, owner, _, _, _, _)) = facts.requests.get(current) else {
                break;
            };
            if owner.0 == req_root.0 {
                break;
            }
            current = owner.0;
        }
        let witness = commands
            .spawn((Root(root), Owner(parent.parent()), CleanupWitness))
            .id();
        let route = CleanupRoute::from_queue(&cleanup, witness, root, wake.0.clone());
        let cleanup_flight = CleanupFlight(route.flight.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            target,
            temporary_dirs,
            complete,
            wake.0.clone(),
            Some(route),
        ));
        let job = job.clone();
        if !BlockingTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| Outcome::<J, V> {
                result: P::try_from((job, cancel, guard.clone())).map(|value| value.into().0),
                _guard: guard,
                _job: PhantomData,
            },
        ))
        .0
        {
            commands.entity(witness).despawn();
            continue;
        }
        commands
            .entity(witness)
            .insert((flight.clone(), cleanup_flight));
        commands.entity(entity).insert((
            Submitted,
            SubmittedParent(parent.parent()),
            Root(root),
            flight,
            OperationState::Running,
        ));
    }
}
