use std::path::PathBuf;

use bevy::prelude::*;
use vmux_ecs::{EntityTarget, Operation, OperationRetained, OperationState};
use vmux_job::{JobRequest, JobResult};

use super::{
    Before, Destination, Directory, EntryCount, Enumerated, Enumerating, Failure, File, InputRoot,
    Observing, OutputRoot, Package, Preflight, Receipt, Relative, Source, Stage, TargetChecked,
    Walked, Work,
};
use vmux_tool::ToolStore;
use vmux_tool::io::{FileIdentity, ObservePath, PathFacts, ReadDirectory};

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (observe_roots, roots_observed, enumerate, select_packages).chain(),
                (target_observed, directory_read, file_observed, preflight).chain(),
            )
                .chain()
                .in_set(Stage::Inspect),
        );
    }
}

fn observe_roots(
    work: Query<
        (Entity, &Work, &ToolStore, &OperationState),
        (With<Before>, Without<Observing>, Without<Failure>),
    >,
    mut commands: Commands,
) {
    for (entity, work, store, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let path = match work.path.strip_prefix("~") {
            Ok(relative) => store.paths.home().join(relative),
            Err(_) => work.path.clone(),
        };
        commands.spawn((
            Name::new("Import source"),
            Operation::bundle("tool.import.input").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            InputRoot,
            JobRequest(ObservePath { path }),
        ));
        commands.spawn((
            Name::new("Import destination"),
            Operation::bundle("tool.import.output").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            OutputRoot,
            JobRequest(ObservePath {
                path: store.paths.dotfiles_dir(),
            }),
        ));
        commands.entity(entity).insert(Observing);
    }
}

fn roots_observed(
    paths: Query<
        (Entity, &ChildOf, &JobResult<ObservePath>),
        Or<(With<InputRoot>, With<OutputRoot>)>,
    >,
    mut commands: Commands,
) {
    for (entity, parent, result) in &paths {
        commands.entity(entity).remove::<JobResult<ObservePath>>();
        match &result.0 {
            Ok(Ok(facts)) => {
                commands.entity(entity).insert(facts.clone());
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
            }
        }
    }
}

fn enumerate(
    work: Query<
        (Entity, &OperationState),
        (
            With<Observing>,
            Without<Enumerating>,
            Without<Enumerated>,
            Without<Failure>,
        ),
    >,
    roots: Query<(&ChildOf, &PathFacts, Has<InputRoot>, Has<OutputRoot>)>,
    mut commands: Commands,
) {
    for (entity, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let mut source = None;
        let mut destination = None;
        for (parent, facts, input, output) in &roots {
            if parent.parent() != entity {
                continue;
            }
            if input {
                source = Some(&facts.path);
            }
            if output {
                destination = Some(&facts.path);
            }
        }
        let (Some(source), Some(destination)) = (source, destination) else {
            continue;
        };
        if source.starts_with(destination) || destination.starts_with(source) {
            commands
                .entity(entity)
                .insert(Failure("dotfile import overlaps the Tools root".into()));
            continue;
        }
        commands.entity(entity).insert((
            Source(source.clone()),
            Destination(destination.clone()),
            Enumerating,
            JobRequest(ReadDirectory {
                path: source.clone(),
                limit: 4096,
            }),
        ));
    }
}

fn select_packages(
    work: Query<
        (
            Entity,
            &OperationState,
            &Destination,
            &JobResult<ReadDirectory>,
        ),
        (With<Enumerating>, Without<Enumerated>, Without<Failure>),
    >,
    mut commands: Commands,
) {
    for (entity, state, destination, result) in &work {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(JobResult<ReadDirectory>, Enumerating)>();
        let entries = match &result.0 {
            Ok(Ok(entries)) if entries.exists && entries.is_directory => entries,
            Ok(Ok(_)) => {
                commands
                    .entity(entity)
                    .insert(Failure("import source is no longer a directory".into()));
                continue;
            }
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
        };
        let mut count = 0;
        for entry in &entries.entries {
            let Some(name) = entry.name.to_str() else {
                continue;
            };
            if !entry.file_type.is_dir()
                || name.is_empty()
                || name.starts_with('.')
                || name.contains(['/', '\\'])
            {
                continue;
            }
            count += 1;
            let target = destination.0.join(name);
            let package = commands
                .spawn((
                    Name::new(name.to_string()),
                    Package,
                    Operation::bundle("tool.import.package").unwrap().running(),
                    OperationRetained,
                    ChildOf(entity),
                    Source(entry.path.clone()),
                    Destination(target.clone()),
                    Receipt::default(),
                    JobRequest(ObservePath { path: target }),
                ))
                .id();
            commands.spawn((
                Name::new("Read package directory"),
                Operation::bundle("tool.import.directory")
                    .unwrap()
                    .running(),
                OperationRetained,
                ChildOf(entity),
                EntityTarget::<Package>::new(package),
                Directory(0),
                Source(entry.path.clone()),
                Relative(PathBuf::new()),
                JobRequest(ReadDirectory {
                    path: entry.path.clone(),
                    limit: 4096,
                }),
            ));
        }
        if count == 0 {
            commands
                .entity(entity)
                .insert(Failure("no Stow packages found".into()));
        }
        commands.entity(entity).insert(Enumerated);
    }
}

fn target_observed(
    packages: Query<
        (Entity, &ChildOf, &JobResult<ObservePath>),
        (With<Package>, Without<TargetChecked>),
    >,
    mut commands: Commands,
) {
    for (entity, owner, result) in &packages {
        commands
            .entity(entity)
            .remove::<JobResult<ObservePath>>()
            .insert(TargetChecked);
        match &result.0 {
            Ok(Ok(facts)) if facts.metadata.is_none() => {}
            Ok(Ok(_)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("Tools dotfile package already exists".into()));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
        }
    }
}

fn directory_read(
    directories: Query<
        (
            Entity,
            &ChildOf,
            &EntityTarget<Package>,
            &Directory,
            &JobResult<ReadDirectory>,
        ),
        Without<Walked>,
    >,
    packages: Query<&Source, With<Package>>,
    mut work: Query<(&OperationState, &mut EntryCount)>,
    mut commands: Commands,
) {
    for (entity, owner, package, depth, result) in &directories {
        commands
            .entity(entity)
            .remove::<JobResult<ReadDirectory>>()
            .insert(Walked);
        let Ok((state, mut count)) = work.get_mut(owner.parent()) else {
            continue;
        };
        if *state != OperationState::Running {
            continue;
        }
        let entries = match &result.0 {
            Ok(Ok(entries)) if entries.exists && entries.is_directory => entries,
            Ok(Ok(_)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("import source directory disappeared".into()));
                continue;
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
        };
        let Ok(source) = packages.get(vmux_ecs::EntityTargetOps(*package).entity()) else {
            continue;
        };
        for entry in &entries.entries {
            count.0 += 1;
            if count.0 > 100_000 || depth.0 >= 128 {
                commands.entity(owner.parent()).insert(Failure(
                    "dotfile tree exceeds its entry or depth bound".into(),
                ));
                break;
            }
            let Ok(relative) = entry.path.strip_prefix(&source.0) else {
                continue;
            };
            if entry.file_type.is_dir() {
                commands.spawn((
                    Name::new("Read nested dotfile directory"),
                    Operation::bundle("tool.import.directory")
                        .unwrap()
                        .running(),
                    OperationRetained,
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    Directory(depth.0 + 1),
                    Source(entry.path.clone()),
                    Relative(relative.to_path_buf()),
                    JobRequest(ReadDirectory {
                        path: entry.path.clone(),
                        limit: 4096,
                    }),
                ));
            } else if entry.file_type.is_file() {
                commands.spawn((
                    Name::new("Observe source file"),
                    Operation::bundle("tool.import.file").unwrap().running(),
                    OperationRetained,
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    File,
                    Source(entry.path.clone()),
                    Relative(relative.to_path_buf()),
                    JobRequest(ObservePath {
                        path: entry.path.clone(),
                    }),
                ));
            } else {
                commands
                    .entity(owner.parent())
                    .insert(Failure("unsupported entry in dotfile package".into()));
                break;
            }
        }
    }
}

fn file_observed(
    files: Query<(Entity, &ChildOf, &JobResult<ObservePath>), With<File>>,
    mut commands: Commands,
) {
    for (entity, parent, result) in &files {
        commands.entity(entity).remove::<JobResult<ObservePath>>();
        let metadata = match &result.0 {
            Ok(Ok(facts)) => facts
                .metadata
                .as_ref()
                .filter(|metadata| metadata.is_file()),
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
        };
        let Some(metadata) = metadata else {
            commands
                .entity(parent.parent())
                .insert(Failure("import file is no longer regular".into()));
            continue;
        };
        match FileIdentity::from_metadata(metadata) {
            Ok(identity) => {
                commands.entity(entity).insert(identity);
            }
            Err(error) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.to_string()));
            }
        }
    }
}

fn preflight(
    work: Query<
        (Entity, &OperationState),
        (With<Enumerated>, Without<Preflight>, Without<Failure>),
    >,
    packages: Query<(&ChildOf, Has<TargetChecked>), With<Package>>,
    directories: Query<(&ChildOf, Has<Walked>), With<Directory>>,
    files: Query<(&ChildOf, Has<FileIdentity>), With<File>>,
    mut commands: Commands,
) {
    for (entity, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        if packages
            .iter()
            .any(|(owner, done)| owner.parent() == entity && !done)
            || directories
                .iter()
                .any(|(owner, done)| owner.parent() == entity && !done)
            || files
                .iter()
                .any(|(owner, done)| owner.parent() == entity && !done)
        {
            continue;
        }
        commands.entity(entity).insert(Preflight);
    }
}
