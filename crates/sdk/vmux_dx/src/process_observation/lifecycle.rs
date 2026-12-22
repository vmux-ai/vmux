use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{JobRequest, JobResult};

use super::{
    Active, DrainRequests, Drained, Failed, Incoming, Owner, Pending, Phase, Read, Received,
    Request, Returned, Scope, Step, Submitted, WakeRequests,
};
use crate::Lease;
use crate::driver::debug::{Flight, Task};
use crate::execution::Failure;
use crate::signals::SignalDriver;

pub(super) struct LifecyclePlugin;

impl bevy_app::Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, cancel)
            .add_systems(
                Update,
                (initialize, collect, cancel).chain().in_set(Step::Prepare),
            )
            .add_systems(Update, (submit, drain, wake).chain().in_set(Step::Finalize));
    }
}

fn initialize(incoming: Incoming, scope: Scope, mut commands: Commands) {
    for (entity, request, parent) in &incoming {
        if !scope.valid(request, parent) {
            commands.entity(entity).insert((
                Phase::Processes,
                Failed(Failure::message("Process observation owner changed")),
            ));
            continue;
        }
        commands.entity(entity).insert((
            Phase::Processes,
            Operation::bundle("dx.processes").unwrap().running(),
        ));
    }
}

fn collect(results: Returned, mut commands: Commands) {
    for (entity, owner, parent, job_owner, result) in &results {
        if parent.parent() != owner.0 || !vmux_job::JobOwnership::accepts(job_owner, Some(parent)) {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .remove::<JobResult<Task<Read>>>();
            continue;
        }
        match &result.0 {
            Ok(report) => match &report.result {
                Ok(output) => {
                    commands.entity(entity).insert((
                        output.clone(),
                        Received,
                        OperationState::Succeeded,
                    ));
                }
                Err(error) => {
                    commands.entity(owner.0).insert(Failed(error.clone()));
                }
            },
            Err(error) => {
                commands
                    .entity(owner.0)
                    .insert(Failed(Failure::message(error.clone())));
            }
        }
        commands.entity(entity).remove::<JobResult<Task<Read>>>();
    }
}

fn submit(
    pending: Pending,
    requests: Query<&Request, Without<Failed>>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, owner, read, parent) in &pending {
        if parent.parent() != owner.0 {
            continue;
        }
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = loans.get(request.context).ok().map(|loan| loan.0.clone());
        let (task, flight) = Task::new(read.clone(), loan, Vec::new(), wake.0.clone());
        commands.entity(entity).insert((
            Submitted,
            JobRequest(task),
            flight,
            OperationState::Running,
        ));
        wake.0.wake_by_ref();
    }
}

fn cancel(
    requests: Active,
    scope: Scope,
    children: Query<(Entity, &Owner), With<Read>>,
    mut commands: Commands,
) {
    for (entity, request, parent) in &requests {
        if SignalDriver::pending().is_none() && scope.valid(request, parent) {
            continue;
        }
        commands.entity(entity).insert(Failed(Failure::interrupted(
            SignalDriver::pending().unwrap_or(15),
        )));
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
}

fn drain(
    requests: DrainRequests,
    flights: Query<(&Owner, &Flight)>,
    io: Query<(Entity, &Owner), With<Read>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for entity in &requests {
        if flights.iter().any(|(owner, flight)| {
            owner.0 == entity && crate::driver::debug::FlightOps(flight).pending()
        }) {
            continue;
        }
        for (child, owner) in &io {
            if owner.0 == entity {
                commands.entity(child).despawn();
            }
        }
        commands.entity(entity).insert(Drained);
        wake.0.wake_by_ref();
    }
}

fn wake(
    requests: WakeRequests,
    io: Query<(&Owner, &OperationState), With<Read>>,
    wake: Res<JobWake>,
) {
    for entity in &requests {
        if !io
            .iter()
            .any(|(owner, state)| owner.0 == entity && *state == OperationState::Running)
        {
            wake.0.wake_by_ref();
        }
    }
}
