use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, OperationState, Ready};
use vmux_job::JobSet;
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, Lane,
};

use crate::debug::jobs::{Flight, FlightPending, Guard};
use crate::execution::Failure;
use crate::platform::SignalPending;
use crate::storage_runtime::jobs::{Capture, Payload, ToolOutput};
use crate::{Attempt, Lease};

pub use state::Spec;
pub(crate) use state::{Drained, Failed, Opened, Owner, Pid};
use state::{Phase, Read, ReadOutcome, Received, Submitted, SubmittedParent, User};

mod observe;
mod state;

pub(crate) struct ProcessObservationPlugin;

impl bevy_app::Plugin for ProcessObservationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ReadOutcome>::default(),
            observe::ObservePlugin,
        ))
        .configure_sets(
            Update,
            (Step::Prepare, Step::Observe, Step::Finalize)
                .chain()
                .in_set(Stage),
        )
        .configure_sets(
            Update,
            Stage.in_set(JobSet::Apply).after(crate::Stage::Execute),
        )
        .add_systems(PreUpdate, cancel)
        .add_systems(
            Update,
            (initialize, collect, cancel).chain().in_set(Step::Prepare),
        )
        .add_systems(Update, (submit, drain, wake).chain().in_set(Step::Finalize));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Stage;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Prepare,
    Observe,
    Finalize,
}

fn initialize(
    incoming: Query<(Entity, &Spec, &ChildOf), (Without<OperationState>, Without<Failed>)>,
    owners: Query<(&Attempt, &ChildOf)>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, request, parent) in &incoming {
        let valid = owners.get(parent.parent()).is_ok_and(|(attempt, context)| {
            attempt.0 == request.attempt
                && context.parent() == request.context
                && states
                    .get(request.context)
                    .is_ok_and(|state| *state == OperationState::Running)
        });
        if !valid {
            commands.entity(entity).insert((
                Phase::Processes,
                Failed(Failure::message("Process observation owner changed")),
            ));
            continue;
        }
        commands.entity(entity).insert((
            Phase::Processes,
            OperationBundle::named("dx.processes").running(),
        ));
    }
}

fn collect(
    results: Query<
        (
            Entity,
            &Owner,
            &ChildOf,
            &SubmittedParent,
            Option<&ReadOutcome>,
            Option<&BlockingTaskFailed<ReadOutcome>>,
        ),
        (
            Or<(With<ReadOutcome>, With<BlockingTaskFailed<ReadOutcome>>)>,
            Without<Received>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        if parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .try_remove::<(ReadOutcome, BlockingTaskFailed<ReadOutcome>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match result {
            Ok(output) => {
                commands.entity(entity).insert((
                    ToolOutput(output),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error));
            }
        }
        commands
            .entity(entity)
            .try_remove::<(ReadOutcome, BlockingTaskFailed<ReadOutcome>)>();
    }
}

fn submit(
    pending: Query<
        (Entity, &Owner, &Read, &ChildOf),
        (
            Without<Submitted>,
            Without<BlockingTaskRunning<ReadOutcome>>,
        ),
    >,
    requests: Query<&Spec, Without<Failed>>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    runtime: Res<BlockingRuntime>,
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
        let capture = Capture {
            environment: read.environment.clone(),
            directory: read.directory.clone(),
            program: read.program.clone(),
            arguments: read.arguments.clone(),
        };
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        if BlockingTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| ReadOutcome {
                result: Payload::<Output>::try_from((capture, cancel)).map(|value| value.0),
                _guard: guard,
            },
        ))
        .0
        {
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}

fn cancel(
    requests: Query<(Entity, &Spec, &ChildOf), Without<Drained>>,
    owners: Query<(&Attempt, &ChildOf)>,
    states: Query<&OperationState>,
    children: Query<(Entity, &Owner), With<Read>>,
    mut commands: Commands,
) {
    for (entity, request, parent) in &requests {
        let valid = owners.get(parent.parent()).is_ok_and(|(attempt, context)| {
            attempt.0 == request.attempt
                && context.parent() == request.context
                && states
                    .get(request.context)
                    .is_ok_and(|state| *state == OperationState::Running)
        });
        if SignalPending::from(()).0.is_none() && valid {
            continue;
        }
        commands.entity(entity).insert(Failed(Failure::interrupted(
            SignalPending::from(()).0.unwrap_or(15),
        )));
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
}

fn drain(
    requests: Query<
        Entity,
        (
            With<Spec>,
            Without<Drained>,
            Or<(With<Failed>, With<Ready>)>,
        ),
    >,
    flights: Query<(&Owner, &Flight)>,
    io: Query<(Entity, &Owner), With<Read>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for entity in &requests {
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
        {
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
    requests: Query<Entity, (With<Spec>, Without<Failed>, Without<Ready>)>,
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
