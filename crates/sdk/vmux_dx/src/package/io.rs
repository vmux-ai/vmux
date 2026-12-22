use super::Scope;
use super::Stage;
use super::Witness;
use super::queries::Loans;
use super::queries::Queued;
use super::queries::Returned;
use super::state::AcceptedIo;
use super::state::Failed;
use super::state::Optional;
use super::state::Received;
use super::state::Submitted;
use crate::debug::jobs::Task;
use crate::execution::Failure;
use crate::package::jobs::Scoped;
use crate::storage_runtime::jobs::StorageJob;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::OperationState;
use vmux_job::JobPlugin;
use vmux_job::JobRequest;
use vmux_job::JobResult;

pub(super) struct IoPlugin<J: StorageJob>(std::marker::PhantomData<fn() -> J>);

impl<J: StorageJob> Default for IoPlugin<J> {
    fn default() -> Self {
        Self(std::marker::PhantomData)
    }
}

impl<J: StorageJob> bevy_app::Plugin for IoPlugin<J> {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Task<Scoped<J>>>::default())
            .add_systems(Update, collect::<J>.in_set(Stage::Collect))
            .add_systems(Update, submit::<J>.in_set(Stage::Submit));
    }
}

fn collect<J: StorageJob>(
    results: Returned<J>,
    inputs: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    optional: Query<(), With<Optional>>,
    mut commands: Commands,
) {
    for (entity, owner, parent, job_owner, result) in &results {
        let current = inputs.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current
            || parent.parent() != owner.0
            || !vmux_job::JobOwnership::accepts(job_owner, Some(parent))
        {
            commands
                .entity(entity)
                .insert((Received, OperationState::Canceled))
                .remove::<JobResult<Task<Scoped<J>>>>();
            continue;
        }
        match &result.0 {
            Ok(report) => match &report.result {
                Ok(value) => {
                    commands.entity(entity).insert(value.clone());
                }
                Err(error) => {
                    if !optional.contains(entity) && !failures.contains(owner.0) {
                        commands.entity(owner.0).insert(Failed(error.clone()));
                    }
                }
            },
            Err(error) => {
                if !failures.contains(owner.0) {
                    commands
                        .entity(owner.0)
                        .insert(Failed(Failure::message(error.clone())));
                }
            }
        }
        commands
            .entity(entity)
            .insert((Received, OperationState::Succeeded))
            .remove::<JobResult<Task<Scoped<J>>>>();
    }
}

fn submit<J: StorageJob>(
    pending: Queued<J>,
    loans: Loans,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    let Loans {
        staging,
        keys,
        certificates,
        targets: loans,
        ..
    } = loans;
    for (entity, owner, job) in &pending {
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        if failures.contains(owner.0) {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let mut temporary = Vec::new();
        if let Ok(value) = staging.get(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Some(value) = keys.directory(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Ok(value) = certificates.get(owner.0) {
            temporary.push(value.0.clone());
        }
        let (task, flight) = Task::new(Scoped(job.clone()), loan, temporary, wake.0.clone());
        commands.spawn((
            Witness {
                owner: owner.0,
                context: scope.context,
            },
            flight.clone(),
            Name::new("Native package IO"),
            vmux_ecs::CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            AcceptedIo {
                context: scope.context,
                attempt: scope.attempt,
            },
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}
