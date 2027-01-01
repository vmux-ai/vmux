use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::WorkerTaskFailed;

use super::{
    Change, Executing, Manifest, Outcome, PackageRequester, Process, Ready, Stage, Started,
};
use crate::Store;
use crate::io::{Execute, ExecuteOutcome};
use crate::storage::{ReadOutcome, ReadSpec, StoreLease, WriteOutcome, WriteSpec};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RunPhase {
    Execute,
    Commit,
}

pub(super) struct RunPlugin;

impl Plugin for RunPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (RunPhase::Execute, RunPhase::Commit)
                .chain()
                .in_set(Stage::Run),
        )
        .add_systems(
            Update,
            (begin, read, execute, received)
                .chain()
                .in_set(RunPhase::Execute),
        )
        .add_systems(
            Update,
            (reconcile, written).chain().in_set(RunPhase::Commit),
        );
    }
}

fn begin(
    operations: Query<
        (Entity, &PackageRequester, &Store, &OperationState),
        (With<Change>, Without<Started>),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, package_requester, store, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(wake) = &wake {
            let _ = crate::BoundStoreWaker::from((&store.execution, wake.0.clone()));
        }
        let Ok(lease) = crate::Lease::try_from(&store.execution) else {
            continue;
        };
        commands.entity(entity).insert((
            Started,
            StoreLease { _lease: lease },
            ReadSpec { retain_lease: true },
            OperationState::Running,
        ));
        if let Ok(mut requester) = commands.get_entity(package_requester.0) {
            requester.insert(OperationState::Running);
        }
    }
}

fn read(
    operations: Query<(Entity, &ReadOutcome, &OperationState), With<Change>>,
    mut commands: Commands,
) {
    for (entity, result, state) in &operations {
        commands.entity(entity).remove::<ReadOutcome>();
        if *state != OperationState::Running {
            continue;
        }
        match &result.0 {
            Ok(manifest) => {
                commands.entity(entity).insert(Manifest(manifest.clone()));
            }
            Err(error) => {
                commands.entity(entity).insert(Outcome(Err(error.clone())));
            }
        }
    }
}

fn execute(
    operations: Query<
        (Entity, Option<&Process>, &OperationState),
        (
            With<Change>,
            With<Manifest>,
            Without<Executing>,
            Without<Ready>,
            Without<Outcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, process, state) in &operations {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(process) = process {
            commands.entity(entity).insert((
                Executing,
                Execute {
                    program: process.program.clone(),
                    arguments: process.arguments.clone(),
                    environment: process.environment.clone(),
                    timeout: process.timeout,
                },
            ));
        } else {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn received(
    operations: Query<
        (
            Entity,
            Option<&ExecuteOutcome>,
            Option<&WorkerTaskFailed<ExecuteOutcome>>,
            &OperationState,
        ),
        (
            With<Change>,
            With<Executing>,
            Or<(With<ExecuteOutcome>, With<WorkerTaskFailed<ExecuteOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &operations {
        commands
            .entity(entity)
            .remove::<(ExecuteOutcome, WorkerTaskFailed<ExecuteOutcome>, Executing)>();
        if *state != OperationState::Running {
            continue;
        }
        let output = match (outcome, failed) {
            (Some(ExecuteOutcome(Ok(Some(output)))), _) => &output.0,
            (Some(ExecuteOutcome(Ok(None))), _) => {
                commands
                    .entity(entity)
                    .insert(Outcome(Err("package manager is not installed".into())));
                continue;
            }
            (Some(ExecuteOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Outcome(Err(error.clone())));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Outcome(Err(failed.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        if output.status.success() {
            commands.entity(entity).insert(Ready);
        } else {
            let mut error = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if error.is_empty() {
                error = format!("package manager exited with {}", output.status);
            }
            commands.entity(entity).insert(Outcome(Err(error)));
        }
    }
}

fn reconcile(
    mut operations: Query<
        (Entity, &Change, &mut Manifest, &OperationState),
        (
            With<Ready>,
            Without<WriteSpec>,
            Without<WriteOutcome>,
            Without<Outcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, change, mut manifest, state) in &mut operations {
        if *state != OperationState::Running {
            continue;
        }
        let present = manifest
            .0
            .packages
            .get(change.id.0.as_str())
            .is_some_and(|packages| packages.iter().any(|package| package == &change.item));
        if present == change.enabled {
            commands.entity(entity).insert(Outcome(Ok(())));
            continue;
        }
        manifest.0 = crate::ToolsManifest::from((
            mem::take(&mut manifest.0),
            change.id.0.as_str(),
            change.item.as_str(),
            change.enabled,
        ));
        commands.entity(entity).insert(WriteSpec {
            manifest: manifest.0.clone(),
            retain_lease: true,
        });
    }
}

fn written(operations: Query<(Entity, &WriteOutcome), With<Change>>, mut commands: Commands) {
    for (entity, result) in &operations {
        commands
            .entity(entity)
            .remove::<WriteOutcome>()
            .insert(Outcome(result.0.clone()));
    }
}
