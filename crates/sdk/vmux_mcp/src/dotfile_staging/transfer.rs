use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

use super::{
    Copied, CopiesComplete, Copying, CreatingDirectory, CreatingStaging, Destination, Directory,
    Failure, File, Package, Preflight, Relative, Source, Stage, Staging,
};
use vmux_os::installer::temporary::{CreateTemporary, CreateTemporaryOutcome, TemporaryTransfer};
use vmux_tool::io::{
    BytesCopied, CopyFile, CopyFileOutcome, CreateDirectory, CreateDirectoryOutcome, FileIdentity,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TransferPhase {
    Staging,
    Copy,
}

pub(super) struct TransferPlugin;

impl Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (TransferPhase::Staging, TransferPhase::Copy)
                .chain()
                .in_set(Stage::Transfer),
        )
        .add_systems(
            Update,
            (create_staging, staging_created)
                .chain()
                .in_set(TransferPhase::Staging),
        )
        .add_systems(
            Update,
            (copy, directories_created, files_copied, copied)
                .chain()
                .in_set(TransferPhase::Copy),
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
        commands.entity(entity).insert((
            CreatingStaging,
            TemporaryTransfer::default(),
            CreateTemporary {
                root: destination.0.clone(),
            },
        ));
    }
}

fn staging_created(
    work: Query<
        (
            Entity,
            &TemporaryTransfer,
            Option<&CreateTemporaryOutcome>,
            Option<&BlockingTaskFailed<CreateTemporaryOutcome>>,
            Has<CreateTemporary>,
        ),
        With<CreatingStaging>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    mut commands: Commands,
) {
    for (entity, transfer, outcome, failed, requested) in &work {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands.entity(entity).remove::<(
            CreatingStaging,
            TemporaryTransfer,
            CreateTemporaryOutcome,
            BlockingTaskFailed<CreateTemporaryOutcome>,
        )>();
        if let Ok(staging) = transfer.receiver.try_recv() {
            commands.entity(entity).insert(Staging(staging));
        }
        match (outcome, failed) {
            (Some(CreateTemporaryOutcome(Ok(()))), _) => {}
            (Some(CreateTemporaryOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {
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
        let mut next: Option<(
            Entity,
            (bool, &Path),
            &EntityTarget<Package>,
            &Source,
            &Relative,
            Option<&FileIdentity>,
            bool,
        )> = None;
        let mut active = false;
        for (
            entry,
            owner,
            package,
            source,
            relative,
            identity,
            directory,
            creating,
            copying,
            copied,
        ) in &entries
        {
            if owner.parent() != entity || copied {
                continue;
            }
            if creating || copying {
                active = true;
                break;
            }
            let key = (!directory, source.0.as_path());
            if next.is_none_or(|(_, previous, ..)| key < previous) {
                next = Some((entry, key, package, source, relative, identity, directory));
            }
        }
        if active {
            continue;
        }
        let Some((entry, _, package, source, relative, identity, directory)) = next else {
            continue;
        };
        let Ok(name) = packages.get(vmux_ecs::EntityTargetOps(*package).entity()) else {
            continue;
        };
        let target = staging.0.path.join(name.as_str()).join(&relative.0);
        if directory {
            commands
                .entity(entry)
                .insert((CreatingDirectory, CreateDirectory { path: target }));
        } else if let Some(identity) = identity {
            commands.entity(entry).insert((
                Copying,
                CopyFile {
                    source: source.0.clone(),
                    target,
                    expected: *identity,
                },
            ));
        }
    }
}

fn directories_created(
    entries: Query<
        (
            Entity,
            &ChildOf,
            Option<&CreateDirectoryOutcome>,
            Option<&BlockingTaskFailed<CreateDirectoryOutcome>>,
        ),
        (
            With<CreatingDirectory>,
            Or<(
                With<CreateDirectoryOutcome>,
                With<BlockingTaskFailed<CreateDirectoryOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, owner, outcome, failed) in &entries {
        commands.entity(entity).remove::<(
            CreatingDirectory,
            CreateDirectoryOutcome,
            BlockingTaskFailed<CreateDirectoryOutcome>,
        )>();
        match (outcome, failed) {
            (Some(CreateDirectoryOutcome(Ok(_))), _) => {
                commands.entity(entity).insert(Copied);
            }
            (Some(CreateDirectoryOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn files_copied(
    entries: Query<
        (
            Entity,
            &ChildOf,
            Option<&CopyFileOutcome>,
            Option<&BlockingTaskFailed<CopyFileOutcome>>,
        ),
        (
            With<Copying>,
            Or<(
                With<CopyFileOutcome>,
                With<BlockingTaskFailed<CopyFileOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, owner, outcome, failed) in &entries {
        commands.entity(entity).remove::<(
            Copying,
            CopyFileOutcome,
            BlockingTaskFailed<CopyFileOutcome>,
        )>();
        match (outcome, failed) {
            (Some(CopyFileOutcome(Ok(bytes))), _) => {
                commands
                    .entity(entity)
                    .insert((Copied, BytesCopied(bytes.0)));
            }
            (Some(CopyFileOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {}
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
