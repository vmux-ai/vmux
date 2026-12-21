use std::path::PathBuf;

use bevy::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};

use super::{
    Copied, CopiesComplete, Copying, CreateDotfileTemp, CreatingDirectory, CreatingStaging,
    Destination, Directory, Failure, File, Package, Preflight, Relative, Source, Stage, Staging,
};
use vmux_artifact::temporary::{CreateTemporary, TemporaryTransfer};
use vmux_tool::io::{BytesCopied, CopyFile, CreateDirectory, FileIdentity};

pub(super) struct TransferPlugin;

impl Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (create_staging, staging_created).chain(),
                (copy, directories_created, files_copied, copied).chain(),
            )
                .chain()
                .in_set(Stage::Transfer),
        );
    }
}

fn create_staging(
    work: Query<
        (Entity, &Destination, &OperationState),
        (
            With<Preflight>,
            Without<CreatingStaging>,
            Without<Staging>,
            Without<Failure>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, destination, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let transfer = TemporaryTransfer::default();
        commands.entity(entity).insert((
            CreatingStaging,
            transfer.clone(),
            JobRequest(CreateDotfileTemp(CreateTemporary {
                root: destination.0.clone(),
                transfer,
            })),
        ));
    }
}

fn staging_created(
    work: Query<
        (
            Entity,
            &TemporaryTransfer,
            Option<&JobResult<CreateDotfileTemp>>,
            Has<JobRequest<CreateDotfileTemp>>,
        ),
        With<CreatingStaging>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, transfer, result, requested) in &work {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(CreatingStaging, JobResult<CreateDotfileTemp>)>();
        if let Some(staging) = transfer.0.lock().unwrap().take() {
            commands.entity(entity).insert(Staging(staging));
        }
        match result.map(|result| &result.0) {
            Some(Ok(Ok(()))) => {}
            Some(Ok(Err(error))) | Some(Err(error)) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
            None => {
                commands
                    .entity(entity)
                    .insert(Failure("staging creation did not complete".into()));
            }
        }
    }
}

fn copy(
    work: Query<(Entity, &Staging, &OperationState), (Without<CopiesComplete>, Without<Failure>)>,
    entries: Query<(
        Entity,
        &ChildOf,
        &EntityTarget<Package>,
        &Source,
        &Relative,
        Option<&FileIdentity>,
        Has<Directory>,
        Has<CreatingDirectory>,
        Has<Copying>,
        Has<Copied>,
    )>,
    packages: Query<&Name, With<Package>>,
    mut commands: Commands,
) {
    for (entity, staging, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let mut next = None;
        let mut active = false;
        for (entry, owner, _, source, _, _, directory, creating, copying, copied) in &entries {
            if owner.parent() != entity || copied {
                continue;
            }
            if creating || copying {
                active = true;
                break;
            }
            let key = (!directory, source.0.clone());
            if next
                .as_ref()
                .is_none_or(|(_, previous): &(Entity, (bool, PathBuf))| key < *previous)
            {
                next = Some((entry, key));
            }
        }
        if active {
            continue;
        }
        let Some((entry, _)) = next else {
            continue;
        };
        let (_, _, package, source, relative, identity, directory, ..) =
            entries.get(entry).unwrap();
        let Ok(name) = packages.get(vmux_ecs::EntityTargetOps(*package).entity()) else {
            continue;
        };
        let target = staging.0.path.join(name.as_str()).join(&relative.0);
        if directory {
            commands.entity(entry).insert((
                CreatingDirectory,
                JobRequest(CreateDirectory { path: target }),
            ));
        } else if let Some(identity) = identity {
            commands.entity(entry).insert((
                Copying,
                JobRequest(CopyFile {
                    source: source.0.clone(),
                    target,
                    expected: identity.clone(),
                }),
            ));
        }
    }
}

fn directories_created(
    entries: Query<(Entity, &ChildOf, &JobResult<CreateDirectory>), With<CreatingDirectory>>,
    mut commands: Commands,
) {
    for (entity, owner, result) in &entries {
        commands
            .entity(entity)
            .remove::<(CreatingDirectory, JobResult<CreateDirectory>)>();
        match &result.0 {
            Ok(Ok(created)) => {
                commands.entity(entity).insert((Copied, created.clone()));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
        }
    }
}

fn files_copied(
    entries: Query<(Entity, &ChildOf, &JobResult<CopyFile>), With<Copying>>,
    mut commands: Commands,
) {
    for (entity, owner, result) in &entries {
        commands
            .entity(entity)
            .remove::<(Copying, JobResult<CopyFile>)>();
        match &result.0 {
            Ok(Ok(bytes)) => {
                commands
                    .entity(entity)
                    .insert((Copied, BytesCopied(bytes.0)));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
        }
    }
}

fn copied(
    work: Query<
        (Entity, &OperationState),
        (With<Staging>, Without<CopiesComplete>, Without<Failure>),
    >,
    entries: Query<(&ChildOf, Has<Copied>), Or<(With<File>, With<Directory>)>>,
    mut commands: Commands,
) {
    for (entity, state) in &work {
        if *state != OperationState::Running
            || entries
                .iter()
                .any(|(owner, copied)| owner.parent() == entity && !copied)
        {
            continue;
        }
        commands.entity(entity).insert(CopiesComplete);
    }
}
