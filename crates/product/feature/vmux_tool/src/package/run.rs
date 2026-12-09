use bevy::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::{JobRequest, JobResult};

use super::{Change, Executing, Manifest, Outcome, Process, Ready, Stage, Started};
use crate::ToolStore;
use crate::io::Execute;
use crate::storage::{ReadRequest, ReadResult, StoreLease, WriteRequest, WriteResult};

pub(super) struct RunPlugin;

impl Plugin for RunPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (begin, read, execute, received, reconcile, written)
                .chain()
                .in_set(Stage::Run),
        );
    }
}

fn begin(
    operations: Query<(Entity, &Change, &ToolStore, &OperationState), Without<Started>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, change, store, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(wake) = &wake {
            crate::ToolStoreOps(store).bind_waker(wake.0.clone());
        }
        let Some(lease) = crate::ToolStoreOps(store).lease() else {
            continue;
        };
        commands.entity(entity).insert((
            Started,
            StoreLease { _lease: lease },
            ReadRequest { retain_lease: true },
            OperationState::Running,
        ));
        if let Ok(mut requester) = commands.get_entity(change.requester) {
            requester.insert(OperationState::Running);
        }
    }
}

fn read(
    operations: Query<(Entity, &ReadResult, &OperationState), With<Change>>,
    mut commands: Commands,
) {
    for (entity, result, state) in &operations {
        commands.entity(entity).remove::<ReadResult>();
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
            commands
                .entity(entity)
                .insert((Executing, JobRequest(process.0.clone())));
        } else {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn received(
    operations: Query<
        (Entity, &JobResult<Execute>, &OperationState),
        (With<Change>, With<Executing>),
    >,
    mut commands: Commands,
) {
    for (entity, result, state) in &operations {
        commands
            .entity(entity)
            .remove::<(JobResult<Execute>, Executing)>();
        if *state != OperationState::Running {
            continue;
        }
        let output = match &result.0 {
            Ok(Ok(Some(output))) => &output.0,
            Ok(Ok(None)) => {
                commands
                    .entity(entity)
                    .insert(Outcome(Err("package manager is not installed".into())));
                continue;
            }
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(Outcome(Err(error.clone())));
                continue;
            }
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
            Without<WriteRequest>,
            Without<WriteResult>,
            Without<Outcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, change, mut manifest, state) in &mut operations {
        if *state != OperationState::Running {
            continue;
        }
        let present = if change.id.is("mcp") {
            manifest.0.mcp.servers.contains_key(&change.item)
        } else {
            crate::ToolsManifestOps(&manifest.0).contains(change.id.id(), &change.item)
        };
        if present == change.enabled {
            commands.entity(entity).insert(Outcome(Ok(())));
            continue;
        }
        if change.id.is("mcp") {
            manifest.0.mcp.servers.remove(&change.item);
        } else {
            crate::ToolsManifestMut(&mut manifest.0).set_package(
                change.id.id(),
                &change.item,
                change.enabled,
            );
        }
        commands.entity(entity).insert(WriteRequest {
            manifest: manifest.0.clone(),
            retain_lease: true,
        });
    }
}

fn written(operations: Query<(Entity, &WriteResult), With<Change>>, mut commands: Commands) {
    for (entity, result) in &operations {
        commands
            .entity(entity)
            .remove::<WriteResult>()
            .insert(Outcome(result.0.clone()));
    }
}
