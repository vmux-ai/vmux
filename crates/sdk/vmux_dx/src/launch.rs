use crate::Assigned;
use crate::Attempt;
use crate::Completed;
use crate::ExecuteStep;
use crate::ExecutionSet;
use crate::InputRow;
use crate::Lease;
use crate::Mailbox;
use crate::Parallel;
use crate::Predecessor;
use crate::Predecessors;
use crate::Running;
use crate::Settings;
use crate::Started;
use crate::Step;
use crate::debug;
use crate::environment::EnvVar;
use crate::host_steps::ReadyNativeStep;
use crate::repository::Checkout;
use crate::reset;
use crate::steps::ResetLayoutStep;
use crate::steps::StorageCheckStep;
use crate::steps::StorageCleanStep;
use crate::steps::StorageFinishStep;
use crate::steps::StoragePreflightStep;
use crate::steps::StorageStatusStep;
use crate::storage_runtime;
use std::ffi::OsStr;

use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

pub(crate) struct LaunchPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    StorageLifecycle,
    StorageMaintenance,
    Reset,
}

impl bevy_app::Plugin for LaunchPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                Phase::StorageLifecycle,
                Phase::StorageMaintenance,
                Phase::Reset,
            )
                .chain()
                .in_set(ExecutionSet::Dispatch),
        )
        .add_systems(Update, start.in_set(ExecuteStep::Start))
        .add_systems(
            Update,
            (
                assign_storage_check,
                assign_storage_preflight,
                assign_storage_finish,
            )
                .chain()
                .in_set(Phase::StorageLifecycle),
        )
        .add_systems(
            Update,
            (assign_storage_status, assign_storage_clean)
                .chain()
                .in_set(Phase::StorageMaintenance),
        )
        .add_systems(Update, assign_reset_layout.in_set(Phase::Reset));
    }
}

fn start(
    steps: Query<
        (
            Entity,
            Has<debug::Work>,
            &ChildOf,
            Option<&Predecessor>,
            Option<&Predecessors>,
            Has<Parallel>,
            &Attempt,
        ),
        (With<Step>, Without<Running>, Without<Completed>),
    >,
    running: Query<(Entity, Has<Parallel>), With<Running>>,
    completed: Query<Entity, With<Completed>>,
    operations: Query<InputRow, Without<CliOutcome>>,
    mailbox: Single<&Mailbox>,
    reads: Query<&OperationState, With<crate::repository::Read>>,
    mut commands: Commands,
) {
    let any_running = !running.is_empty();
    let any_serial_running = running.iter().any(|(_, parallel)| !parallel);
    if any_serial_running
        || reads
            .iter()
            .any(|state| matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    let mut started_any = false;
    for (entity, requested, parent, predecessor, predecessors, parallel, attempt) in &steps {
        if !parallel && (any_running || started_any) {
            continue;
        }
        if predecessor.is_some_and(|previous| !completed.contains(previous.0)) {
            continue;
        }
        if predecessors
            .is_some_and(|deps| deps.0.iter().any(|previous| !completed.contains(*previous)))
        {
            continue;
        }
        let Ok(operation) = operations.get(parent.parent()) else {
            continue;
        };
        if *operation.state != OperationState::Running {
            continue;
        };
        let mut captured_settings = operation.settings.clone();
        if let Some(executable) = operation.executable {
            captured_settings.0.values.insert(
                ("VMUX_DX_PROVIDER_EXECUTABLE").into(),
                (executable.path.as_path().as_os_str()).into(),
            );
        }
        let mut step = commands.entity(entity);
        step.insert((
            Started {
                context: parent.parent(),
                attempt: attempt.0,
            },
            debug::Captured {
                root: parent.parent(),
                attempt: attempt.0,
            },
            operation.checkout.clone(),
            captured_settings,
            Running,
            OperationState::Running,
        ));
        if requested {
            step.insert(debug::Lease(operation.lease.map(|lease| lease.0.clone())));
        }
        mailbox.wake.unpark();
        started_any = true;
        if !parallel {
            break;
        }
    }
}

fn assign_storage_check(
    requests: Query<(Entity, &StorageCheckStep, &Started, &Settings), ReadyNativeStep>,
    loans: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, _, started, _) in &requests {
        commands.entity(entity).insert((
            Assigned,
            storage_runtime::Spec::from(storage_runtime::RequestKind::Check),
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(loans.get(started.context).ok().map(|lease| lease.0.clone())),
        ));
    }
}

fn assign_storage_preflight(
    requests: Query<(Entity, &StoragePreflightStep, &Started, &Settings), ReadyNativeStep>,
    loans: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, _, started, _) in &requests {
        commands.entity(entity).insert((
            Assigned,
            storage_runtime::Spec::from(storage_runtime::RequestKind::Preflight),
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(loans.get(started.context).ok().map(|lease| lease.0.clone())),
        ));
    }
}

fn assign_storage_finish(
    requests: Query<(Entity, &StorageFinishStep, &Started, &Settings), ReadyNativeStep>,
    loans: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, step, started, _) in &requests {
        commands.entity(entity).insert((
            Assigned,
            storage_runtime::Spec {
                profile: Some(step.0.clone()),
                ..storage_runtime::Spec::from(storage_runtime::RequestKind::Finish)
            },
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(loans.get(started.context).ok().map(|lease| lease.0.clone())),
        ));
    }
}

fn assign_storage_status(
    requests: Query<(Entity, &StorageStatusStep, &Started, &Settings), ReadyNativeStep>,
    loans: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, _, started, _) in &requests {
        commands.entity(entity).insert((
            Assigned,
            storage_runtime::Spec::from(storage_runtime::RequestKind::Report),
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(loans.get(started.context).ok().map(|lease| lease.0.clone())),
        ));
    }
}

fn assign_storage_clean(
    requests: Query<(Entity, &StorageCleanStep, &Started, &Settings), ReadyNativeStep>,
    loans: Query<&Lease>,
    mut commands: Commands,
) {
    for (entity, step, started, settings) in &requests {
        commands.entity(entity).insert((
            Assigned,
            storage_runtime::Spec {
                apply: step.apply
                    || EnvVar::from((&settings.0, "VMUX_BUILD_STORAGE_APPLY")).0
                        == Some(OsStr::new("1")),
                allowed_targets: step.allowed_targets.clone(),
                ..storage_runtime::Spec::from(storage_runtime::RequestKind::Clean)
            },
            storage_runtime::Captured {
                root: started.context,
                attempt: started.attempt,
            },
            storage_runtime::Loan(loans.get(started.context).ok().map(|lease| lease.0.clone())),
        ));
    }
}

fn assign_reset_layout(
    requests: Query<(Entity, &ResetLayoutStep, &Started, &Checkout, &Settings), ReadyNativeStep>,
    mut commands: Commands,
) {
    for (entity, _, started, _, _) in &requests {
        commands.trigger(reset::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
        });
        commands.entity(entity).insert(Assigned);
    }
}
