use super::Admitted;
use super::Failed;
use super::Io;
use super::Lease;
use super::Owner;
use super::Queued;
use super::Request;
use super::Root;
use super::Stage;
use super::queries::Scope;
use super::state::CleanupWitness;
use super::state::Optional;
use super::state::Submitted;
use crate::driver::debug::CleanupQueue;
use crate::driver::debug::IoJob;
use crate::driver::debug::IoValue;
use crate::driver::debug::Task;
use crate::driver::debug::TemporaryValue;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::JobWake;
use vmux_ecs::OperationState;
use vmux_job::JobOwner;
use vmux_job::JobOwnerOps;
use vmux_job::JobPlugin;
use vmux_job::JobRequest;
use vmux_job::JobResult;

pub(super) struct IoPlugin<J: IoJob>(std::marker::PhantomData<fn() -> J>);

impl<J: IoJob> Default for IoPlugin<J> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<J: IoJob> bevy_app::Plugin for IoPlugin<J> {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Task<J>>::default())
            .add_observer(queue::<J>)
            .add_systems(Update, collect::<J>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J>.in_set(Stage::Submit));
    }
}

fn queue<J: IoJob>(added: On<Add<J>>, mut commands: Commands) {
    commands.entity(added.entity).insert(Queued);
}

fn collect<J: IoJob>(
    receipts: Receipts<J>,
    roots: Query<(Entity, &Root, Option<&Failed>), With<Request>>,
    states: Query<&OperationState, Without<Io>>,
    scope: Scope,
    mut commands: Commands,
) {
    for (entity, result, owner, parent, optional) in &receipts {
        let Ok((request, root, failed)) = roots.get(parent.parent()) else {
            continue;
        };
        if !scope.live(request)
            || !JobOwnerOps(owner).accepts(Some(parent))
            || failed.is_some()
            || !states
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        let report = match &result.0 {
            Ok(report) => report,
            Err(error) => {
                commands
                    .entity(request)
                    .insert(Failed(Failure::message(error.clone())));
                commands.entity(entity).insert(OperationState::Failed);
                continue;
            }
        };
        let value = match &report.result {
            Ok(value) => value,
            Err(error) => {
                commands.entity(request).insert(Failed(error.clone()));
                commands.entity(entity).insert(OperationState::Failed);
                continue;
            }
        };
        if let Err(error) = value.validate(optional) {
            commands.entity(request).insert(Failed(error));
            commands.entity(entity).insert(OperationState::Failed);
            continue;
        }
        commands
            .entity(entity)
            .insert((value.clone(), OperationState::Succeeded))
            .remove::<JobResult<Task<J>>>();
    }
}

fn submit<J: IoJob>(
    pending: Accepted<J>,
    scope: Scope,
    loans: Loans,
    wake: Res<JobWake>,
    cleanup: Res<CleanupQueue>,
    mut commands: Commands,
) {
    for (entity, job, parent) in &pending {
        if !scope.live(parent.parent()) {
            continue;
        }
        let mut current = parent.parent();
        let mut target = None;
        let mut temporary = Vec::new();
        loop {
            if let Ok(lease) = loans.leases.get(current) {
                target = lease.0.clone();
            }
            for (directory, owner) in &loans.temporary {
                if owner.parent() == current {
                    temporary.push(directory.0.clone());
                }
            }
            let Ok((root, owner, _, _, _, _)) = scope.requests.get(current) else {
                break;
            };
            if owner.0 == root.0 {
                break;
            }
            current = owner.0;
        }
        let root = scope.requests.get(parent.parent()).unwrap().0.0;
        let witness = commands
            .spawn((Root(root), Owner(parent.parent()), CleanupWitness))
            .id();
        let route =
            crate::driver::debug::CleanupQueueOps(&cleanup).route(witness, root, wake.0.clone());
        let (task, flight, cleanup_flight) =
            Task::tracked(job.clone(), target, temporary, wake.0.clone(), route);
        commands
            .entity(witness)
            .insert((flight.clone(), cleanup_flight));
        commands.entity(entity).insert((
            Submitted,
            Root(scope.requests.get(parent.parent()).unwrap().0.0),
            flight,
            JobRequest(task),
        ));
        wake.0.wake_by_ref();
    }
}

type Receipts<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobResult<Task<J>>,
        &'static JobOwner<Task<J>>,
        &'static ChildOf,
        Has<Optional>,
    ),
    Without<<J as IoJob>::Data>,
>;

#[derive(SystemParam)]
struct Loans<'w, 's> {
    leases: Query<'w, 's, &'static Lease>,
    temporary: Query<'w, 's, (&'static TemporaryValue, &'static ChildOf)>,
}

type Accepted<'w, 's, J> = Query<
    'w,
    's,
    (Entity, &'static J, &'static ChildOf),
    (With<Io>, With<Admitted>, Without<Submitted>),
>;
