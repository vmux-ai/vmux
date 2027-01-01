use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};
use vmux_job::WorkerTaskFailed;

use vmux_tool::io::{InspectLink, InspectLinkOutcome, ReadDirectory, ReadDirectoryOutcome};
use vmux_tool::observation::{
    Accepted, Detail, Discovered as ObservedDiscovered, Dotfile, Finished, Icon, Id, Item,
    Observation, ObserveProviderRequest, ObservedTool, Operations, Status as ObservedStatus,
    Version,
};
use vmux_tool::state::{OperationKind, Status};
use vmux_tool::tool_inventory::{Manifest, Scan};
use vmux_tool::{ProviderId, Store, ToolTaskSet};

pub(crate) struct DotfileInventoryPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InventoryPhase {
    Scan,
    Publish,
}

impl Plugin for DotfileInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (InventoryPhase::Scan, InventoryPhase::Publish)
                .chain()
                .in_set(ToolTaskSet::Start),
        )
        .add_observer(observe)
        .add_systems(
            Update,
            (packages, directories, links)
                .chain()
                .in_set(InventoryPhase::Scan),
        )
        .add_systems(
            Update,
            (publish_packages, publish)
                .chain()
                .in_set(InventoryPhase::Publish),
        );
    }
}

#[derive(Component)]
struct Listing;

#[derive(Component)]
struct Observing;

#[derive(Component)]
struct Paths {
    root: PathBuf,
    home: PathBuf,
}

#[derive(Component)]
struct Package;

#[derive(Component)]
struct PackageRoot(PathBuf);

#[derive(Component)]
struct Discovered;

#[derive(Component, Default)]
struct EntryCount(usize);

#[derive(Component)]
struct PackageError(String);

#[derive(Component)]
struct PackageReady;

#[derive(Component)]
struct Directory {
    package: Entity,
    depth: usize,
}

#[derive(Component)]
struct DirectoryDone;

#[derive(Component)]
struct Link;

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<&ProviderId>,
    observations: Query<(&ChildOf, &OperationState), With<Observation>>,
    scans: Query<&Store, With<Scan>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers
        .get(request.entity)
        .is_ok_and(|provider| provider.0.0 == "dotfiles")
    {
        return;
    }
    let Ok((parent, state)) = observations.get(request.observation) else {
        return;
    };
    if *state != OperationState::Running {
        return;
    }
    let Ok(store) = scans.get(parent.parent()) else {
        return;
    };
    commands.entity(request.observation).insert((
        Accepted,
        Listing,
        Paths {
            root: store.paths.config_dir.join("tools/dotfiles"),
            home: store.paths.home.to_path_buf(),
        },
        ReadDirectory {
            path: store.paths.config_dir.join("tools/dotfiles"),
            limit: 4096,
        },
    ));
}

fn packages(
    requests: Query<
        (
            Entity,
            &ChildOf,
            &Paths,
            &OperationState,
            Option<&ReadDirectoryOutcome>,
            Option<&WorkerTaskFailed<ReadDirectoryOutcome>>,
        ),
        (
            With<Listing>,
            Or<(
                With<ReadDirectoryOutcome>,
                With<WorkerTaskFailed<ReadDirectoryOutcome>>,
            )>,
        ),
    >,
    manifests: Query<&Manifest>,
    mut commands: Commands,
) {
    for (entity, parent, paths, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Listing,
            ReadDirectoryOutcome,
            WorkerTaskFailed<ReadDirectoryOutcome>,
        )>();
        let entries = match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _) => entries,
            (Some(ReadDirectoryOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Finished {
                    error: Some(error.clone()),
                });
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert(Finished {
                    error: Some(failed.error.to_string()),
                });
                continue;
            }
            (None, None) => continue,
        };
        if entries.exists && !entries.is_directory {
            commands.entity(entity).insert(Finished {
                error: Some("dotfile root is not a directory".into()),
            });
            continue;
        }
        let Ok(manifest) = manifests.get(parent.parent()) else {
            continue;
        };
        let mut discovered = BTreeSet::new();
        for entry in &entries.entries {
            let Some(name) = entry.name.to_str() else {
                continue;
            };
            if entry.file_type.is_dir
                && !name.is_empty()
                && name != "."
                && name != ".."
                && !name.starts_with('.')
                && !name.contains(['/', '\\'])
            {
                discovered.insert(name.to_string());
            }
        }
        let mut names = discovered.clone();
        names.extend(manifest.desired.dotfiles.packages.iter().cloned());
        for name in names {
            let root = paths.root.join(&name);
            let package = commands
                .spawn((
                    Name::new(name.clone()),
                    Id(name.clone()),
                    Package,
                    PackageRoot(root.clone()),
                    EntryCount::default(),
                    ChildOf(entity),
                    EntityTarget::<Observation>::new(entity),
                    OperationRetained,
                    OperationBundle::named("tool.dotfiles.observe").running(),
                ))
                .id();
            if discovered.contains(&name) {
                commands.entity(package).insert(Discovered);
            }
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.starts_with('.')
                || name.contains(['/', '\\'])
            {
                commands.entity(package).insert(PackageError(format!(
                    "invalid dotfile package name: {name}"
                )));
            } else {
                commands.entity(package).insert((
                    Directory { package, depth: 0 },
                    ReadDirectory {
                        path: root,
                        limit: 4096,
                    },
                ));
            }
        }
        commands.entity(entity).insert(Observing);
    }
}

fn directories(
    requests: Query<
        (
            Entity,
            &Directory,
            &EntityTarget<Observation>,
            &OperationState,
            Option<&ReadDirectoryOutcome>,
            Option<&WorkerTaskFailed<ReadDirectoryOutcome>>,
        ),
        (
            Without<DirectoryDone>,
            Or<(
                With<ReadDirectoryOutcome>,
                With<WorkerTaskFailed<ReadDirectoryOutcome>>,
            )>,
        ),
    >,
    paths: Query<&Paths>,
    mut packages: Query<(&PackageRoot, &mut EntryCount), With<Package>>,
    mut commands: Commands,
) {
    for (entity, directory, target, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ReadDirectoryOutcome, WorkerTaskFailed<ReadDirectoryOutcome>)>()
            .insert((DirectoryDone, OperationState::Succeeded));
        let Ok((root, mut count)) = packages.get_mut(directory.package) else {
            continue;
        };
        let Ok(paths) = paths.get(Entity::from(*target)) else {
            continue;
        };
        let entries = match (outcome, failed) {
            (Some(ReadDirectoryOutcome(Ok(entries))), _)
                if entries.exists && entries.is_directory =>
            {
                entries
            }
            (Some(ReadDirectoryOutcome(Ok(_))), _) => {
                commands
                    .entity(directory.package)
                    .insert(PackageError("dotfile package does not exist".into()));
                continue;
            }
            (Some(ReadDirectoryOutcome(Err(error))), _) => {
                commands
                    .entity(directory.package)
                    .insert(PackageError(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(directory.package)
                    .insert(PackageError(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        for entry in &entries.entries {
            count.0 += 1;
            if count.0 > 65536 || directory.depth >= 64 {
                commands.entity(directory.package).insert(PackageError(
                    "dotfile package exceeds traversal bounds".into(),
                ));
                break;
            }
            if entry.file_type.is_dir {
                commands.spawn((
                    Name::new("Dotfile directory"),
                    ChildOf(directory.package),
                    EntityTarget::<Observation>::new(Entity::from(*target)),
                    OperationRetained,
                    OperationBundle::named("tool.dotfiles.directory").running(),
                    Directory {
                        package: directory.package,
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
                commands.spawn((
                    Name::new("Dotfile link"),
                    Link,
                    ChildOf(directory.package),
                    EntityTarget::<Observation>::new(Entity::from(*target)),
                    OperationRetained,
                    OperationBundle::named("tool.dotfiles.link").running(),
                    InspectLink {
                        source: entry.path.clone(),
                        target: paths.home.join(relative),
                    },
                ));
            }
        }
    }
}

fn links(
    requests: Query<
        (
            Entity,
            &OperationState,
            Option<&InspectLinkOutcome>,
            Option<&WorkerTaskFailed<InspectLinkOutcome>>,
        ),
        (
            With<Link>,
            Or<(
                With<InspectLinkOutcome>,
                With<WorkerTaskFailed<InspectLinkOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, state, outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let status = match outcome {
            Some(InspectLinkOutcome(Ok(facts))) if facts.target_type.is_none() => Status::Missing,
            Some(InspectLinkOutcome(Ok(facts)))
                if facts.target_type.is_some_and(|kind| kind.is_symlink())
                    && facts.target.as_ref() == Some(&facts.source) =>
            {
                Status::Installed
            }
            Some(InspectLinkOutcome(Ok(_))) => Status::Conflict,
            _ => Status::Missing,
        };
        commands
            .entity(entity)
            .remove::<(InspectLinkOutcome, WorkerTaskFailed<InspectLinkOutcome>)>()
            .insert((ObservedStatus(status), OperationState::Succeeded));
    }
}

fn publish_packages(
    packages: Query<
        (
            Entity,
            &Name,
            &Id,
            &ChildOf,
            Has<Discovered>,
            Option<&PackageError>,
        ),
        (With<Package>, Without<PackageReady>),
    >,
    directories: Query<(&Directory, Has<DirectoryDone>)>,
    links: Query<(&ChildOf, Option<&ObservedStatus>), With<Link>>,
    observations: Query<(&ChildOf, &OperationState), With<Observation>>,
    manifests: Query<&Manifest>,
    mut commands: Commands,
) {
    for (entity, name, id, parent, discovered, error) in &packages {
        let Ok((scan, state)) = observations.get(parent.parent()) else {
            continue;
        };
        if *state != OperationState::Running {
            continue;
        }
        if directories
            .iter()
            .any(|(directory, done)| directory.package == entity && !done)
            || links
                .iter()
                .any(|(parent, status)| parent.parent() == entity && status.is_none())
        {
            continue;
        }
        let Ok(manifest) = manifests.get(scan.parent()) else {
            continue;
        };
        let managed = discovered || manifest.desired.dotfiles.packages.contains(&id.0);
        let mut linked = 0;
        let mut missing = 0;
        let mut conflicts = 0;
        for (owner, status) in &links {
            if owner.parent() != entity {
                continue;
            }
            let Some(status) = status else {
                continue;
            };
            match status.0 {
                Status::Installed => linked += 1,
                Status::Missing => missing += 1,
                _ => conflicts += 1,
            }
        }
        let (status, detail, operations) = if let Some(error) = error {
            (
                Status::Missing,
                error.0.clone(),
                if managed {
                    vec![OperationKind::Unlink]
                } else {
                    Vec::new()
                },
            )
        } else {
            let status = if conflicts > 0 {
                Status::Conflict
            } else if missing > 0 {
                if managed {
                    Status::Missing
                } else {
                    Status::Available
                }
            } else {
                Status::Installed
            };
            (
                status,
                format!("{linked} linked · {missing} missing · {conflicts} conflicts"),
                if managed {
                    vec![OperationKind::Link, OperationKind::Unlink]
                } else {
                    vec![OperationKind::Link]
                },
            )
        };
        commands.entity(entity).insert((
            ObservedTool {
                id: Id(id.0.clone()),
                name: Name::new(name.as_str().to_string()),
                version: Version(None),
                icon: Icon(None),
                detail: Detail(detail),
                status: ObservedStatus(status),
                operations: Operations(operations),
                item: Item,
            },
            Dotfile,
            PackageReady,
        ));
        if discovered {
            commands.entity(entity).insert(ObservedDiscovered);
        }
    }
}

fn publish(
    observations: Query<(Entity, &OperationState), (With<Observing>, Without<Finished>)>,
    packages: Query<(&ChildOf, Has<PackageReady>), With<Package>>,
    mut commands: Commands,
) {
    for (entity, state) in &observations {
        if *state == OperationState::Running
            && packages
                .iter()
                .all(|(parent, ready)| parent.parent() != entity || ready)
        {
            commands.entity(entity).insert(Finished { error: None });
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::mem;
    use std::os::unix::fs::symlink;
    use std::thread;
    use std::time::{Duration, Instant};

    use vmux_tool::catalog::{Catalog, Item as CatalogItem, ItemData};
    use vmux_tool::observation::Handler;
    use vmux_tool::state::{Item as StateItem, Provider, ToolsSnapshot};
    use vmux_tool::tool_inventory::{RefreshRequest, Registry, Sequence};
    use vmux_tool::{ToolRuntimePlugin, ToolsManifest};

    use crate::dotfiles::DotfileToolPlugin;

    use super::*;

    #[test]
    fn directory_and_link_observations_preserve_home_files_and_adopt_discovered_packages() {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path().join("home");
        let store = Store::from((directory.path().join("config"), home.clone()));
        let package = store.paths.config_dir.join("tools/dotfiles").join("shell");
        fs::create_dir_all(package.join("config")).unwrap();
        fs::create_dir_all(home.join("config")).unwrap();
        fs::write(package.join(".shellrc"), "linked").unwrap();
        fs::write(package.join("config/settings"), "source").unwrap();
        fs::write(package.join("missing"), "missing").unwrap();
        fs::write(home.join("config/settings"), "keep this file").unwrap();
        symlink(package.join(".shellrc"), home.join(".shellrc")).unwrap();
        let mut original = ToolsManifest::default();
        original = ToolsManifest::from((mem::take(&mut original), "missing-declared", true));
        <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &original)).unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            ToolRuntimePlugin,
            DotfileToolPlugin,
        ));
        let registry = app
            .world_mut()
            .spawn((
                Registry::default(),
                Catalog::default(),
                store.clone(),
                ToolsManifest::default(),
                Sequence::default(),
            ))
            .id();
        app.world_mut()
            .spawn((ProviderId(Provider::new("dotfiles")), Handler));
        app.world_mut().trigger(RefreshRequest {
            entity: registry,
            refresh_catalogs: false,
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app.world().get::<Catalog>(registry).unwrap().loaded {
            app.update();
            assert!(
                Instant::now() < deadline,
                "dotfile observation did not drain"
            );
            thread::sleep(Duration::from_millis(2));
        }
        let mut query = app
            .world_mut()
            .query_filtered::<ItemData, With<CatalogItem>>();
        let collected: Vec<(u32, StateItem)> = query
            .iter(app.world())
            .filter(|row| row.parent.parent() == registry)
            .map(|row| {
                (
                    row.order.0,
                    StateItem::from((
                        row.provider,
                        row.id,
                        row.name,
                        row.version,
                        row.icon,
                        row.detail,
                        row.status,
                        row.operations,
                        row.managed,
                    )),
                )
            })
            .collect();
        let catalog = app.world().get::<Catalog>(registry).unwrap();
        let snapshot = ToolsSnapshot::from((catalog, collected.as_slice()));
        let items = &snapshot.categories[0].items;
        let shell = items.iter().find(|item| item.id == "shell").unwrap();
        assert_eq!(shell.status, Status::Conflict);
        assert!(shell.managed);
        assert_eq!(shell.detail, "1 linked · 1 missing · 1 conflicts");
        assert_eq!(
            shell.operations,
            [OperationKind::Link, OperationKind::Unlink]
        );
        assert_eq!(
            items
                .iter()
                .find(|item| item.id == "missing-declared")
                .unwrap()
                .status,
            Status::Missing
        );
        assert_eq!(
            fs::read_to_string(home.join("config/settings")).unwrap(),
            "keep this file"
        );
        assert!(!home.join("missing").exists());
        assert_eq!(
            fs::read_link(home.join(".shellrc")).unwrap(),
            package.join(".shellrc")
        );
        let saved = ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron")).unwrap();
        assert_eq!(saved.dotfiles.packages, ["missing-declared", "shell"]);
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    }
}
