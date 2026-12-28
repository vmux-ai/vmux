use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};
use vmux_job::BlockingTaskFailed;

use super::{
    Adopting, Before, CapturedKind, CapturedPackage, Directory, DirectoryDone, Disable, Discovery,
    DiscoveryOutput, Enable, EntryCount, Failure, File, ImportedCount, LinkState, Loaded, Mutation,
    Names, NativePaths, Package, PackageRoot, Ready, RemoveLinks, Selected, Source, Stage, Target,
};
use crate::dotfiles::{
    ApplyEnabledDotfiles, DisableDotfilePackage, DiscoverDotfilePackages, DotfileLink,
    DotfileLinkState, DotfilePlan, ImportAvailableDotfiles, LinkDotfilePackage, PlanDotfilePackage,
    UnlinkDotfilePackage,
};
use vmux_tool::io::{InspectLink, InspectLinkOutcome, ReadDirectory, ReadDirectoryOutcome};

pub(super) struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                select_inspect,
                select_link,
                select_disable,
                select_unlink,
                select_apply,
            )
                .in_set(Stage::Select),
        )
        .add_systems(Update, (inspect, discover).chain().in_set(Stage::PlanInit))
        .add_systems(
            Update,
            (directories, inspected, finalize)
                .chain()
                .in_set(Stage::PlanCollect),
        )
        .add_systems(
            Update,
            (discovered, import_available)
                .chain()
                .in_set(Stage::DiscoveryComplete),
        );
    }
}

#[derive(QueryFilter)]
struct UnselectedPackage<K: Component> {
    _kind: With<CapturedKind<K>>,
    _loaded: With<Loaded>,
    _names: Without<Names>,
}

fn select_inspect(
    work: Query<(Entity, &CapturedPackage), UnselectedPackage<PlanDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &work {
        commands
            .entity(entity)
            .insert(Names(vec![request.0.clone()]));
    }
}

fn select_link(
    work: Query<(Entity, &CapturedPackage), UnselectedPackage<LinkDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &work {
        commands
            .entity(entity)
            .insert((Names(vec![request.0.clone()]), Mutation, Enable));
    }
}

fn select_disable(
    work: Query<(Entity, &CapturedPackage), UnselectedPackage<DisableDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &work {
        commands.entity(entity).insert((
            Names(vec![request.0.clone()]),
            Mutation,
            RemoveLinks,
            Disable,
        ));
    }
}

fn select_unlink(
    work: Query<(Entity, &CapturedPackage), UnselectedPackage<UnlinkDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &work {
        commands
            .entity(entity)
            .insert((Names(vec![request.0.clone()]), Mutation, RemoveLinks));
    }
}

fn select_apply(
    work: Query<
        (Entity, &Before),
        (
            With<CapturedKind<ApplyEnabledDotfiles>>,
            With<Loaded>,
            Without<Names>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, before) in &work {
        commands
            .entity(entity)
            .insert((Names(before.0.dotfiles.packages.clone()), Mutation));
    }
}

fn inspect(
    work: Query<
        (Entity, &Names, &NativePaths, &OperationState),
        (With<Loaded>, Without<Selected>, Without<Failure>),
    >,
    mut commands: Commands,
) {
    for (entity, names, paths, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        for name in &names.0 {
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.starts_with('.')
                || name.contains(['/', '\\'])
            {
                commands
                    .entity(entity)
                    .insert(Failure(format!("invalid dotfile package name: {name}")));
                break;
            }
            let root = paths.packages.join(name);
            let package = commands
                .spawn((
                    Name::new(name.clone()),
                    Package,
                    PackageRoot(root.clone()),
                    ChildOf(entity),
                ))
                .id();
            commands.spawn((
                Name::new("Inspect dotfile package"),
                OperationBundle::named("tool.dotfile.directory").running(),
                OperationRetained,
                ChildOf(entity),
                EntityTarget::<Package>::new(package),
                Directory { depth: 0 },
                ReadDirectory {
                    path: root,
                    limit: 4096,
                },
            ));
        }
        commands.entity(entity).insert(Selected);
    }
}

fn discover(
    work: Query<
        (
            Entity,
            &NativePaths,
            &OperationState,
            Has<CapturedKind<ImportAvailableDotfiles>>,
        ),
        (
            Or<(
                With<CapturedKind<DiscoverDotfilePackages>>,
                With<CapturedKind<ImportAvailableDotfiles>>,
            )>,
            With<Loaded>,
            Without<Selected>,
            Without<Failure>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, paths, state, importing) in &work {
        if *state == OperationState::Running {
            commands.entity(entity).insert((
                Selected,
                Discovery,
                ReadDirectory {
                    path: paths.packages.clone(),
                    limit: if importing { 4096 } else { 100_000 },
                },
            ));
        }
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

fn directories(
    directories: Query<
        (
            Entity,
            &ChildOf,
            &EntityTarget<Package>,
            &Directory,
            TaskOutcome<ReadDirectoryOutcome>,
        ),
        (Without<DirectoryDone>, TaskDone<ReadDirectoryOutcome>),
    >,
    packages: Query<(&Name, &PackageRoot), With<Package>>,
    mut work: Query<(&NativePaths, &OperationState, &mut EntryCount, Has<Disable>)>,
    mut commands: Commands,
) {
    for (entity, owner, package, directory, task) in &directories {
        let (outcome, failed) = (task.outcome, task.failed);
        commands.entity(entity).insert(DirectoryDone).remove::<(
            ReadDirectoryOutcome,
            BlockingTaskFailed<ReadDirectoryOutcome>,
        )>();
        let Ok((paths, state, mut count, disabling)) = work.get_mut(owner.parent()) else {
            continue;
        };
        if *state != OperationState::Running {
            continue;
        }
        let entries = match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _) => entries,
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
        let Ok((name, root)) = packages.get(vmux_ecs::EntityTargetOps(*package).entity()) else {
            continue;
        };
        if !entries.exists || !entries.is_directory {
            if disabling && directory.depth == 0 {
                continue;
            }
            commands.entity(owner.parent()).insert(Failure(format!(
                "dotfile package does not exist: {}",
                name.as_str()
            )));
            continue;
        }
        for entry in &entries.entries {
            count.0 += 1;
            if count.0 > 100_000 || directory.depth >= 128 {
                commands.entity(owner.parent()).insert(Failure(
                    "dotfile directory traversal exceeds its entry or depth bound".into(),
                ));
                break;
            }
            if entry.file_type.is_dir {
                commands.spawn((
                    Name::new("Inspect dotfile directory"),
                    OperationBundle::named("tool.dotfile.directory").running(),
                    OperationRetained,
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    Directory {
                        depth: directory.depth + 1,
                    },
                    ReadDirectory {
                        path: entry.path.clone(),
                        limit: 4096,
                    },
                ));
            } else if entry.file_type.is_file {
                let Ok(relative) = entry.path.strip_prefix(&root.0) else {
                    continue;
                };
                let target = paths.home.join(relative);
                commands.spawn((
                    Name::new(relative.to_string_lossy().into_owned()),
                    File,
                    Source(entry.path.clone()),
                    Target(target.clone()),
                    ChildOf(owner.parent()),
                    EntityTarget::<Package>::new(vmux_ecs::EntityTargetOps(*package).entity()),
                    OperationBundle::named("tool.dotfile.link.observe").running(),
                    OperationRetained,
                    InspectLink {
                        source: entry.path.clone(),
                        target,
                    },
                ));
            }
        }
    }
}

fn inspected(
    files: Query<
        (Entity, &ChildOf, TaskOutcome<InspectLinkOutcome>),
        (With<File>, Without<LinkState>, TaskDone<InspectLinkOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, owner, task) in &files {
        let (outcome, failed) = (task.outcome, task.failed);
        commands
            .entity(entity)
            .remove::<(InspectLinkOutcome, BlockingTaskFailed<InspectLinkOutcome>)>();
        let state = match (outcome, failed) {
            (Some(InspectLinkOutcome(Ok(facts))), _) => {
                if facts.target_type.is_none() {
                    DotfileLinkState::Missing
                } else if facts.target_type.is_some_and(|kind| kind.is_symlink())
                    && facts.target.as_ref() == Some(&facts.source)
                {
                    DotfileLinkState::Linked
                } else {
                    DotfileLinkState::Conflict
                }
            }
            (Some(InspectLinkOutcome(Err(error))), _) => {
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
        commands.entity(entity).insert(LinkState(state));
    }
}

fn finalize(
    work: Query<
        (
            Entity,
            &Names,
            &OperationState,
            Has<Mutation>,
            Has<RemoveLinks>,
        ),
        (
            With<Selected>,
            Without<Ready>,
            Without<Failure>,
            Without<Adopting>,
        ),
    >,
    directories: Query<(&ChildOf, Has<DirectoryDone>), With<Directory>>,
    files: Query<(&ChildOf, &Source, &Target, Option<&LinkState>), With<File>>,
    mut commands: Commands,
) {
    for (entity, names, state, mutation, removing) in &work {
        if *state != OperationState::Running
            || directories
                .iter()
                .any(|(owner, done)| owner.parent() == entity && !done)
        {
            continue;
        }
        let mut links = Vec::new();
        let mut pending = false;
        for (owner, source, target, state) in &files {
            if owner.parent() != entity {
                continue;
            }
            match state {
                Some(state) => links.push(DotfileLink {
                    source: source.0.clone(),
                    target: target.0.clone(),
                    state: state.0,
                }),
                None => {
                    pending = true;
                }
            }
        }
        if pending {
            continue;
        }
        if mutation
            && !removing
            && links
                .iter()
                .any(|link| link.state == DotfileLinkState::Conflict)
        {
            commands
                .entity(entity)
                .insert(Failure("dotfile plan contains conflicting targets".into()));
            continue;
        }
        links.sort_by(|left, right| left.source.cmp(&right.source));
        commands.entity(entity).insert((
            Ready,
            DotfilePlan {
                package: names.0.first().cloned().unwrap_or_default(),
                links,
            },
        ));
    }
}

fn discovered(
    work: Query<
        (Entity, &OperationState, TaskOutcome<ReadDirectoryOutcome>),
        (With<Discovery>, TaskDone<ReadDirectoryOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, state, task) in &work {
        let (outcome, failed) = (task.outcome, task.failed);
        commands.entity(entity).remove::<(
            ReadDirectoryOutcome,
            BlockingTaskFailed<ReadDirectoryOutcome>,
        )>();
        if *state != OperationState::Running {
            continue;
        }
        match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _) => {
                if entries.exists && !entries.is_directory {
                    commands
                        .entity(entity)
                        .insert(Failure("dotfile package catalog is not a directory".into()));
                    continue;
                }
                let mut names = Vec::new();
                for entry in &entries.entries {
                    if !entry.file_type.is_dir {
                        continue;
                    }
                    if let Some(name) = entry.name.to_str()
                        && !name.is_empty()
                        && name != "."
                        && name != ".."
                        && !name.starts_with('.')
                        && !name.contains(['/', '\\'])
                    {
                        names.push(name.to_string());
                    }
                }
                names.sort_by_key(|name| name.to_ascii_lowercase());
                commands
                    .entity(entity)
                    .insert((Ready, DiscoveryOutput(names)));
            }
            (Some(ReadDirectoryOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn import_available(
    work: Query<
        (Entity, &DiscoveryOutput, &Before, &OperationState),
        (
            With<CapturedKind<ImportAvailableDotfiles>>,
            Without<Mutation>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, packages, before, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let mut imported = 0;
        for package in &packages.0 {
            imported += usize::from(!before.0.dotfiles.packages.contains(package));
        }
        commands.entity(entity).insert((
            Mutation,
            Enable,
            Names(packages.0.clone()),
            ImportedCount(imported),
        ));
    }
}
