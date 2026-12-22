use super::Failed;
use super::Loan;
use super::Received;
use super::Stage;
use super::Submitted;
use super::queries::IssuePending;
use super::queries::ReceiveRequests;
use super::queries::ReceiveResults;
use crate::debug::jobs::Task;
use crate::execution::Failure;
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
        app.add_plugins(JobPlugin::<Task<J>>::default())
            .add_systems(Update, receive::<J>.in_set(Stage::Collect))
            .add_systems(Update, issue::<J>.in_set(Stage::Submit));
    }
}

fn receive<J: StorageJob>(
    results: ReceiveResults<J>,
    requests: ReceiveRequests,
    attempts: Query<&crate::Attempt>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, result, owner, parent, root) in &results {
        let accepted = requests
            .get(root.0)
            .is_ok_and(|(captured, request_parent, failed)| {
                vmux_job::JobOwnership::accepts(owner, Some(parent))
                    && parent.parent() == root.0
                    && request_parent.parent() == captured.root
                    && failed.is_none()
                    && attempts
                        .get(root.0)
                        .is_ok_and(|attempt| attempt.0 == captured.attempt)
                    && states
                        .get(captured.root)
                        .is_ok_and(|state| *state == OperationState::Running)
            });
        if !accepted {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .remove::<JobResult<Task<J>>>();
            continue;
        }
        let result = match &result.0 {
            Ok(report) => report.result.clone(),
            Err(error) => Err(Failure::message(error.clone())),
        };
        match result {
            Ok(value) => {
                commands
                    .entity(entity)
                    .insert((value, Received, OperationState::Succeeded));
            }
            Err(error) => {
                commands.entity(root.0).insert(Failed(error));
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
        commands.entity(entity).remove::<JobResult<Task<J>>>();
    }
}

fn issue<J: StorageJob>(
    pending: IssuePending<J>,
    loans: Query<&Loan>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, operation, root, state) in &pending {
        if *state != OperationState::Running {
            continue;
        }
        let loan = loans.get(root.0).ok().and_then(|loan| loan.0.clone());
        let (task, flight) = Task::new(operation.clone(), loan, Vec::new(), wake.0.clone());
        commands
            .entity(entity)
            .insert((Submitted, flight, JobRequest(task)));
        wake.0.wake_by_ref();
    }
}
