use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};
use vmux_job::BlockingTaskFailed;

use super::{
    Before, Destination, Directory, EntryCount, Enumerated, Enumerating, Failure, File, InputRoot,
    Observing, OutputRoot, Package, Preflight, Receipt, Relative, Source, Stage, TargetChecked,
    Walked, Work,
};
use vmux_tool::Store;
use vmux_tool::io::{
    FileIdentity, ObservePath, ObservePathOutcome, ReadDirectory, ReadDirectoryOutcome,
};

#[derive(Component)]
struct ObservedRoot(PathBuf);

pub(super) struct InspectPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InspectPhase {
    Discover,
    Verify,
}

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (InspectPhase::Discover, InspectPhase::Verify)
                .chain()
                .in_set(Stage::Inspect),
        )
        .add_systems(
            Update,
            (observe_roots, roots_observed, enumerate, select_packages)
                .chain()
                .in_set(InspectPhase::Discover),
        )
        .add_systems(
            Update,
            (target_observed, directory_read, file_observed, preflight)
                .chain()
                .in_set(InspectPhase::Verify),
        );
    }
}

fn observe_roots(
    work: Query<
        (Entity, &Work, &Store, &OperationState),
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
            OperationBundle::named("tool.import.input").running(),
            OperationRetained,
            ChildOf(entity),
            InputRoot,
            ObservePath { path },
        ));
        commands.spawn((
            Name::new("Import destination"),
            OperationBundle::named("tool.import.output").running(),
            OperationRetained,
            ChildOf(entity),
            OutputRoot,
            ObservePath {
                path: store.paths.dotfiles_dir(),
            },
        ));
        commands.entity(entity).insert(Observing);
    }
}

#[derive(QueryData)]
struct TaskOutcome<Out: Component> {
    outcome: Option<&'static Out>,
    failed: Option<&'static BlockingTaskFailed<Out>>,
}

#[derive(QueryFilter)]
struct TaskDone<Out: Component> {
    _done: Or<(With<Out>, With<BlockingTaskFailed<Out>>)>,
}

fn roots_observed(
    paths: Query<
        (Entity, &ChildOf, TaskOutcome<ObservePathOutcome>),
        (
            Or<(With<InputRoot>, With<OutputRoot>)>,
            TaskDone<ObservePathOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, parent, task) in &paths {
        let (outcome, failed) = (task.outcome, task.failed);
        commands
            .entity(entity)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>();
        match (outcome, failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => {
                commands
                    .entity(entity)
                    .insert(ObservedRoot(facts.path.clone()));
            }
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {}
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
    roots: Query<(&ChildOf, &ObservedRoot, Has<InputRoot>, Has<OutputRoot>)>,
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
                source = Some(&facts.0);
            }
            if output {
                destination = Some(&facts.0);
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
            ReadDirectory {
                path: source.clone(),
                limit: 4096,
            },
        ));
    }
}

fn select_packages(
    work: Query<
        (
            Entity,
            &OperationState,
            &Destination,
            TaskOutcome<ReadDirectoryOutcome>,
        ),
        (
            With<Enumerating>,
            Without<Enumerated>,
            Without<Failure>,
            TaskDone<ReadDirectoryOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, state, destination, task) in &work {
        let (outcome, failed) = (task.outcome, task.failed);
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            ReadDirectoryOutcome,
            BlockingTaskFailed<ReadDirectoryOutcome>,
            Enumerating,
        )>();
        let entries = match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _)
                if entries.exists && entries.is_directory =>
            {
                entries
            }
            (Some(ReadDirectoryOutcome(Ok(_))), _) => {
                commands
                    .entity(entity)
                    .insert(Failure("import source is no longer a directory".into()));
                continue;
            }
            (Some(ReadDirectoryOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        let mut count = 0;
        for entry in &entries.entries {
            let Some(name) = entry.name.to_str() else {
                continue;
            };
            if !entry.file_type.is_dir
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
                    OperationBundle::named("tool.import.package").running(),
                    OperationRetained,
                    ChildOf(entity),
                    Source(entry.path.clone()),
                    Destination(target.clone()),
                    Receipt::default(),
                    ObservePath { path: target },
                ))
                .id();
            commands.spawn((
                Name::new("Read package directory"),
                OperationBundle::named("tool.import.directory").running(),
                OperationRetained,
                ChildOf(entity),
                EntityTarget::<Package>::new(package),
                Directory(0),
                Source(entry.path.clone()),
                Relative(PathBuf::new()),
                ReadDirectory {
                    path: entry.path.clone(),
                    limit: 4096,
                },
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
        (Entity, &ChildOf, TaskOutcome<ObservePathOutcome>),
        (
            With<Package>,
            Without<TargetChecked>,
            TaskDone<ObservePathOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, owner, task) in &packages {
        let (outcome, failed) = (task.outcome, task.failed);
        commands
            .entity(entity)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>()
            .insert(TargetChecked);
        match (outcome, failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) if facts.metadata.is_none() => {}
            (Some(ObservePathOutcome(Ok(_))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("Tools dotfile package already exists".into()));
            }
            (Some(ObservePathOutcome(Err(error))), _) => {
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

fn directory_read(
    directories: Query<
        (
            Entity,
            &ChildOf,
            &EntityTarget<Package>,
            &Directory,
            TaskOutcome<ReadDirectoryOutcome>,
        ),
        (Without<Walked>, TaskDone<ReadDirectoryOutcome>),
    >,
    packages: Query<&Source, With<Package>>,
    mut work: Query<(&OperationState, &mut EntryCount)>,
    mut commands: Commands,
) {
    for (entity, owner, package, depth, task) in &directories {
        let (outcome, failed) = (task.outcome, task.failed);
        commands
            .entity(entity)
            .remove::<(
                ReadDirectoryOutcome,
                BlockingTaskFailed<ReadDirectoryOutcome>,
            )>()
            .insert(Walked);
        let Ok((state, mut count)) = work.get_mut(owner.parent()) else {
            continue;
        };
        if *state != OperationState::Running {
            continue;
        }
        let entries = match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _)
                if entries.exists && entries.is_directory =>
            {
                entries
            }
            (Some(ReadDirectoryOutcome(Ok(_))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("import source directory disappeared".into()));
                continue;
            }
            (Some(ReadDirectoryOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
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
            if entry.file_type.is_dir {
                commands.spawn((
                    Name::new("Read nested dotfile directory"),
                    OperationBundle::named("tool.import.directory").running(),
                    OperationRetained,
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    Directory(depth.0 + 1),
                    Source(entry.path.clone()),
                    Relative(relative.to_path_buf()),
                    ReadDirectory {
                        path: entry.path.clone(),
                        limit: 4096,
                    },
                ));
            } else if entry.file_type.is_file {
                commands.spawn((
                    Name::new("Observe source file"),
                    OperationBundle::named("tool.import.file").running(),
                    OperationRetained,
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    File,
                    Source(entry.path.clone()),
                    Relative(relative.to_path_buf()),
                    ObservePath {
                        path: entry.path.clone(),
                    },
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
    files: Query<
        (Entity, &ChildOf, TaskOutcome<ObservePathOutcome>),
        (With<File>, TaskDone<ObservePathOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, parent, task) in &files {
        let (outcome, failed) = (task.outcome, task.failed);
        commands
            .entity(entity)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>();
        let metadata = match (outcome, failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => facts
                .metadata
                .as_ref()
                .filter(|metadata| metadata.is_file()),
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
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
