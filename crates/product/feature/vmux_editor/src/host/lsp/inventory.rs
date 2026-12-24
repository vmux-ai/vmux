use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::profile::{ActiveProfileQuery, ProfilePaths};
use vmux_ecs::{
    EntityTarget, OperationBundle, OperationRetained, OperationState, ToolOperationSet,
};
use vmux_job::BlockingTaskFailed;
use vmux_tool::ToolProviderId;
use vmux_tool::io::{
    FindExecutable, FindExecutableOutcome, ReadDirectory, ReadDirectoryOutcome, ReadFile,
    ReadFileOutcome,
};
use vmux_tool::observation::{
    Accepted, Finished, Observation, ObserveProviderRequest, ObservedPackage, ObservedTool,
};
use vmux_tool::state::ToolStatus;

use super::catalog::Package;
use super::catalog_runtime::{Catalog, RefreshRequest};
use super::package_path::PackageName;
use super::purl::Purl;
use super::store::Receipt;

pub(super) struct LspInventoryPlugin;

impl Plugin for LspInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(observe).add_systems(
            Update,
            (
                directories,
                receipts,
                candidates,
                executables,
                publish_receipts,
                publish,
            )
                .chain()
                .in_set(ToolOperationSet::Observe),
        );
    }
}

#[derive(Component)]
struct Listing;
#[derive(Component)]
struct Reading;
#[derive(Component)]
struct ReadDone;
#[derive(Component)]
struct Expected(PackageName);
#[derive(Component)]
struct WaitingCatalog(u64);
#[derive(Component)]
struct Paths(PathBuf);
#[derive(Component)]
struct Candidates;
#[derive(Component)]
struct Candidate;
#[derive(Component)]
struct Lookup;
#[derive(Component)]
struct Toolchain;
#[derive(Component)]
struct ExecutableFound(bool);

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<&ToolProviderId>,
    observations: Query<&OperationState, With<Observation>>,
    catalogs: Query<&Catalog>,
    profiles: Query<ActiveProfileQuery>,
    mut refresh: MessageWriter<RefreshRequest>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers
        .get(request.entity)
        .is_ok_and(|provider| provider.0.id() == "lsp")
        || observations.get(request.observation).ok() != Some(&OperationState::Running)
    {
        return;
    }
    let Ok(catalog) = catalogs.single() else {
        commands.entity(request.observation).insert((
            Accepted,
            Finished {
                error: Some("LSP catalog is unavailable".into()),
            },
        ));
        return;
    };
    let path = profiles
        .single()
        .ok()
        .map(|profile| profile.directories.0.lsp())
        .unwrap_or_else(|| ProfilePaths::current().lsp());
    let mut observation = commands.entity(request.observation);
    observation.insert((
        Accepted,
        Listing,
        Paths(path.clone()),
        ReadDirectory {
            path: path.join("packages"),
            limit: 4096,
        },
    ));
    if request.refresh_catalogs {
        observation.insert(WaitingCatalog(catalog.revision));
        refresh.write(RefreshRequest);
    }
}

type OutcomeFilter<Out> = Or<(With<Out>, With<BlockingTaskFailed<Out>>)>;

fn directories(
    requests: Query<
        (
            (Entity, &OperationState),
            Option<&ReadDirectoryOutcome>,
            Option<&BlockingTaskFailed<ReadDirectoryOutcome>>,
        ),
        (With<Listing>, OutcomeFilter<ReadDirectoryOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, state), outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(
                Listing,
                ReadDirectoryOutcome,
                BlockingTaskFailed<ReadDirectoryOutcome>,
            )>()
            .insert(Reading);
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
                error: Some("LSP package root is not a directory".into()),
            });
            continue;
        }
        for entry in &entries.entries {
            if !entry.file_type.is_dir {
                continue;
            }
            let Some(name) = entry.name.to_str() else {
                continue;
            };
            let Ok(name) = PackageName::parse(name) else {
                continue;
            };
            commands.spawn((
                Name::new("LSP receipt"),
                Expected(name),
                ChildOf(entity),
                EntityTarget::<Observation>::new(entity),
                OperationRetained,
                OperationBundle::try_new("lsp.receipt").unwrap().running(),
                ReadFile {
                    path: entry.path.join("vmux-receipt.json"),
                    limit: 1024 * 1024,
                },
            ));
        }
    }
}

fn receipts(
    requests: Query<
        (
            (Entity, &Expected, &OperationState),
            Option<&ReadFileOutcome>,
            Option<&BlockingTaskFailed<ReadFileOutcome>>,
        ),
        (Without<ReadDone>, OutcomeFilter<ReadFileOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, expected, state), outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ReadFileOutcome, BlockingTaskFailed<ReadFileOutcome>)>()
            .insert((ReadDone, OperationState::Succeeded));
        let bytes = match outcome {
            Some(ReadFileOutcome(Ok(bytes))) => bytes.0.as_ref(),
            _ => None,
        };
        if let Some(bytes) = bytes
            && let Ok(receipt) = serde_json::from_slice::<Receipt>(bytes)
            && receipt.name == expected.0
        {
            commands.entity(entity).insert(receipt);
        }
    }
}

fn candidates(
    observations: Query<
        (Entity, &OperationState, &Paths, Option<&WaitingCatalog>),
        (With<Reading>, Without<Candidates>, Without<Finished>),
    >,
    pending: Query<(&ChildOf, Has<ReadDone>), With<Expected>>,
    receipts: Query<(&Receipt, &ChildOf)>,
    catalogs: Query<&Catalog>,
    packages: Query<(Entity, &Package)>,
    mut commands: Commands,
) {
    let Ok(catalog) = catalogs.single() else {
        return;
    };
    for (entity, state, paths, waiting) in &observations {
        if *state != OperationState::Running
            || !catalog.ready
            || waiting.is_some_and(|waiting| catalog.revision <= waiting.0)
            || pending
                .iter()
                .any(|(parent, done)| parent.parent() == entity && !done)
        {
            continue;
        }
        let mut installed = BTreeSet::new();
        for (receipt, parent) in &receipts {
            if parent.parent() == entity {
                installed.insert(receipt.name.clone());
            }
        }
        for (package_entity, package) in &packages {
            if installed.contains(&package.name) {
                continue;
            }
            let candidate = commands
                .spawn((
                    Name::new(package.name.as_str().to_string()),
                    Candidate,
                    ChildOf(entity),
                    EntityTarget::<Package>::new(package_entity),
                ))
                .id();
            for command in package.bin.keys() {
                commands.spawn((
                    Name::new("LSP executable lookup"),
                    Lookup,
                    ChildOf(candidate),
                    EntityTarget::<Observation>::new(entity),
                    OperationRetained,
                    OperationBundle::try_new("lsp.executable")
                        .unwrap()
                        .running(),
                    FindExecutable {
                        command: command.as_str().to_string(),
                        explicit: Some(paths.0.join("bin").join(command.as_str())),
                    },
                ));
            }
            if let Some(source) = Purl::parse(&package.source_id)
                && let Some(command) = source.toolchain()
            {
                commands.spawn((
                    Name::new("LSP toolchain lookup"),
                    Lookup,
                    Toolchain,
                    ChildOf(candidate),
                    EntityTarget::<Observation>::new(entity),
                    OperationRetained,
                    OperationBundle::try_new("lsp.toolchain").unwrap().running(),
                    FindExecutable {
                        command: command.to_string(),
                        explicit: None,
                    },
                ));
            }
        }
        commands.entity(entity).insert(Candidates);
    }
}

fn executables(
    requests: Query<
        (
            (Entity, &OperationState, Has<Toolchain>),
            Option<&FindExecutableOutcome>,
            Option<&BlockingTaskFailed<FindExecutableOutcome>>,
        ),
        (With<Lookup>, OutcomeFilter<FindExecutableOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, state, toolchain), outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let found = match outcome {
            Some(FindExecutableOutcome(Ok(facts))) => {
                facts.path.is_some()
                    && (toolchain
                        || !facts
                            .explicit
                            .is_some_and(|kind| kind.is_file() || kind.is_symlink()))
            }
            _ => false,
        };
        commands
            .entity(entity)
            .remove::<(
                FindExecutableOutcome,
                BlockingTaskFailed<FindExecutableOutcome>,
            )>()
            .insert((ExecutableFound(found), OperationState::Succeeded));
    }
}

#[derive(Component)]
struct ReceiptsPublished;

fn publish_receipts(
    observations: Query<
        (Entity, &OperationState),
        (
            With<Candidates>,
            Without<ReceiptsPublished>,
            Without<Finished>,
        ),
    >,
    receipts: Query<(&Receipt, &ChildOf)>,
    packages: Query<&Package>,
    mut commands: Commands,
) {
    for (entity, state) in &observations {
        if *state != OperationState::Running {
            continue;
        }
        for (receipt, parent) in &receipts {
            if parent.parent() != entity {
                continue;
            }
            let package = packages.iter().find(|package| package.name == receipt.name);
            let latest = package
                .and_then(|package| Purl::parse(&package.source_id))
                .and_then(|source| source.version);
            let status =
                if receipt.version.is_some() && latest.is_some() && receipt.version != latest {
                    ToolStatus::Outdated
                } else {
                    ToolStatus::Installed
                };
            let detail = package
                .map(|package| package.description.clone())
                .filter(|description| !description.is_empty())
                .unwrap_or_else(|| "Vmux-managed language tool".into());
            commands.spawn((
                ObservedPackage::new(
                    ObservedTool::new(
                        receipt.name.as_str().to_string(),
                        receipt.name.as_str().to_string(),
                        receipt.version.clone(),
                        None,
                        detail,
                        status,
                        Vec::new(),
                    ),
                    true,
                ),
                ChildOf(entity),
            ));
        }
        commands.entity(entity).insert(ReceiptsPublished);
    }
}

fn publish(
    observations: Query<
        (Entity, &OperationState),
        (With<Candidates>, With<ReceiptsPublished>, Without<Finished>),
    >,
    candidates: Query<(Entity, &ChildOf, Option<&EntityTarget<Package>>), With<Candidate>>,
    lookups: Query<(&ChildOf, Option<&ExecutableFound>, Has<Toolchain>), With<Lookup>>,
    packages: Query<&Package>,
    mut commands: Commands,
) {
    for (entity, state) in &observations {
        if *state != OperationState::Running {
            continue;
        }
        if candidates.iter().any(|(candidate, parent, _)| {
            parent.parent() == entity
                && lookups
                    .iter()
                    .any(|(owner, found, _)| owner.parent() == candidate && found.is_none())
        }) {
            continue;
        }
        for (candidate, parent, target) in &candidates {
            if parent.parent() != entity {
                continue;
            }
            let Some(package) = target.and_then(|target| {
                packages
                    .get(vmux_ecs::EntityTargetOps(*target).entity())
                    .ok()
            }) else {
                continue;
            };
            let source = Purl::parse(&package.source_id);
            let mut on_path = false;
            let mut toolchain = false;
            for (owner, found, is_toolchain) in &lookups {
                if owner.parent() == candidate && found.is_some_and(|found| found.0) {
                    if is_toolchain {
                        toolchain = true;
                    } else {
                        on_path = true;
                    }
                }
            }
            let installable = source
                .as_ref()
                .is_some_and(|source| source.kind == "github")
                || toolchain;
            if !on_path && !installable {
                continue;
            }
            let detail = if on_path {
                "Available on PATH".into()
            } else {
                package.description.clone()
            };
            let status = if on_path {
                ToolStatus::Installed
            } else {
                ToolStatus::Available
            };
            commands.spawn((
                ObservedPackage::new(
                    ObservedTool::new(
                        package.name.as_str().to_string(),
                        package.name.as_str().to_string(),
                        source.and_then(|source| source.version),
                        None,
                        detail,
                        status,
                        Vec::new(),
                    ),
                    false,
                ),
                ChildOf(entity),
            ));
        }
        commands.entity(entity).insert(Finished { error: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::{App, Plugin};
    use bevy_ecs::prelude::{Add, Commands, Entity, Name, On, Query, Res, Resource, With};
    use vmux_tool::io::{DirectoryEntries, DirectoryEntry, ExecutableFacts, FileBytes};

    #[derive(Resource)]
    struct NativeInputs {
        directory: vmux_test::TestTempDir,
        npm: bool,
        catalog_version: u8,
    }

    struct NativeInputsPlugin;

    impl Plugin for NativeInputsPlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(files)
                .add_observer(directories)
                .add_observer(paths);
        }
    }

    fn files(
        trigger: On<Add<ReadFile>>,
        requests: Query<(Entity, &ReadFile)>,
        inputs: Res<NativeInputs>,
        mut commands: Commands,
    ) {
        for (entity, request) in &requests {
            if entity != trigger.event_target() {
                continue;
            }
            let bytes = if request
                .path
                .file_name()
                .is_some_and(|name| name == "registry.json")
            {
                format!(r#"[
{{"name":"github-tool","source":{{"id":"pkg:github/acme/github-tool@1"}},"bin":{{"github-tool":"bin"}}}},
{{"name":"npm-tool","source":{{"id":"pkg:npm/npm-tool@1"}},"bin":{{"npm-tool":"bin"}}}},
{{"name":"unknown-tool","source":{{"id":"pkg:unsupported/unknown-tool@1"}},"bin":{{"unknown-tool":"bin"}}}},
{{"name":"installed-tool","source":{{"id":"pkg:github/acme/installed-tool@{}"}},"bin":{{"installed-tool":"bin"}}}}
]"#, inputs.catalog_version).into_bytes()
            } else {
                assert!(
                    request
                        .path
                        .file_name()
                        .is_some_and(|name| name == "vmux-receipt.json")
                );
                br#"{"name":"installed-tool","version":"1","source_id":"pkg:github/acme/installed-tool@1","bin":{}}"#.to_vec()
            };
            commands
                .entity(entity)
                .remove::<ReadFile>()
                .insert(ReadFileOutcome(Ok(FileBytes(Some(bytes)))));
        }
    }

    fn directories(
        trigger: On<Add<ReadDirectory>>,
        requests: Query<Entity, With<ReadDirectory>>,
        inputs: Res<NativeInputs>,
        mut commands: Commands,
    ) {
        for entity in &requests {
            if entity != trigger.event_target() {
                continue;
            }
            let entry = DirectoryEntry {
                name: "installed-tool".into(),
                path: inputs.directory.path().join("installed-tool"),
                file_type: inputs
                    .directory
                    .path()
                    .metadata()
                    .unwrap()
                    .file_type()
                    .into(),
            };
            commands
                .entity(entity)
                .remove::<ReadDirectory>()
                .insert(ReadDirectoryOutcome(Ok(DirectoryEntries {
                    exists: true,
                    is_directory: inputs.directory.path().is_dir(),
                    entries: vec![entry],
                })));
        }
    }

    fn paths(
        trigger: On<Add<FindExecutable>>,
        requests: Query<(Entity, &FindExecutable)>,
        inputs: Res<NativeInputs>,
        mut commands: Commands,
    ) {
        for (entity, request) in &requests {
            if entity != trigger.event_target() {
                continue;
            }
            let path = if request.command == "npm" && inputs.npm {
                Some(inputs.directory.path().join("npm"))
            } else {
                None
            };
            commands
                .entity(entity)
                .remove::<FindExecutable>()
                .insert(FindExecutableOutcome(Ok(ExecutableFacts {
                    path,
                    explicit: None,
                })));
        }
    }

    struct Fixture {
        app: App,
        provider: Entity,
        profile: Entity,
    }

    impl Fixture {
        fn new(npm: bool) -> Self {
            let mut app = App::new();
            app.add_plugins((
                vmux_job::JobsPlugin,
                vmux_tool::io::ObservationIoPlugin,
                super::super::catalog::CatalogPlugin,
                LspInventoryPlugin,
                NativeInputsPlugin,
            ))
            .insert_resource(NativeInputs {
                directory: vmux_test::TestTempDir::new("vmux-ed-src-host-lsp-inventory").unwrap(),
                npm,
                catalog_version: 2,
            });
            let paths = ProfilePaths::current();
            let profile = app
                .world_mut()
                .spawn((
                    Name::new("Active fixture"),
                    vmux_ecs::profile::ActiveProfile(vmux_ecs::profile::Profile::current()),
                    vmux_ecs::profile::ProfileDirectories(paths.clone()),
                ))
                .id();
            app.world_mut()
                .spawn(vmux_ecs::profile::ProfileDirectories(paths));
            let provider = app
                .world_mut()
                .spawn(ToolProviderId(vmux_tool::state::ToolProvider::new("lsp")))
                .id();
            Self {
                app,
                provider,
                profile,
            }
        }

        fn observe(&mut self) -> Entity {
            let entity = self
                .app
                .world_mut()
                .spawn((
                    Observation,
                    OperationBundle::try_new("test.lsp.observe")
                        .unwrap()
                        .running(),
                    OperationRetained,
                ))
                .id();
            self.app.world_mut().trigger(ObserveProviderRequest {
                entity: self.provider,
                observation: entity,
                refresh_catalogs: false,
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while self.app.world().get::<Finished>(entity).is_none() {
                self.app.update();
                assert!(
                    std::time::Instant::now() < deadline,
                    "LSP observation did not finish"
                );
            }
            entity
        }

        fn items(
            &mut self,
            observation: Entity,
        ) -> std::collections::BTreeMap<String, (ToolStatus, Option<String>)> {
            let mut items = std::collections::BTreeMap::new();
            for (parent, id, status, version) in self
                .app
                .world_mut()
                .query::<(
                    &ChildOf,
                    &vmux_tool::observation::Id,
                    &vmux_tool::observation::Status,
                    &vmux_tool::observation::Version,
                )>()
                .iter(self.app.world())
            {
                if parent.parent() == observation {
                    items.insert(id.0.clone(), (status.0, version.0.clone()));
                }
            }
            items
        }
    }

    #[test]
    fn canonical_lsp_inventory_joins_receipts_versions_and_native_toolchain_facts() {
        for npm in [false, true] {
            let mut fixture = Fixture::new(npm);
            fixture.app.update();
            let observation = fixture.observe();
            let items = fixture.items(observation);
            assert_eq!(items["github-tool"].0, ToolStatus::Available);
            assert_eq!(items.contains_key("npm-tool"), npm);
            assert!(!items.contains_key("unknown-tool"));
            assert_eq!(
                items["installed-tool"],
                (ToolStatus::Outdated, Some("1".into()))
            );
        }
    }

    #[test]
    fn a_non_directory_package_root_refuses_inventory_instead_of_publishing_an_empty_success() {
        let mut fixture = Fixture::new(true);
        fixture.app.update();
        let path = fixture
            .app
            .world()
            .resource::<NativeInputs>()
            .directory
            .path()
            .to_path_buf();
        let retained = vmux_test::TestTempDir::new("vmux-ed-src-host-lsp-inventory").unwrap();
        let original = retained.path().join("original");
        std::fs::rename(&path, &original).unwrap();
        std::fs::write(&path, b"foreign file").unwrap();
        let observation = fixture.observe();
        assert!(
            fixture
                .app
                .world()
                .get::<Finished>(observation)
                .unwrap()
                .error
                .is_some()
        );
        assert!(fixture.items(observation).is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"foreign file");
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(original, path).unwrap();
    }

    #[test]
    fn inactive_profile_directories_cannot_hide_active_catalog_replacement() {
        let mut fixture = Fixture::new(true);
        fixture.app.update();
        let observation = fixture.observe();
        assert_eq!(
            fixture.items(observation)["installed-tool"].0,
            ToolStatus::Outdated
        );
        fixture
            .app
            .world_mut()
            .resource_mut::<NativeInputs>()
            .catalog_version = 1;
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.profile)
            .remove::<vmux_ecs::profile::ActiveProfile>();
        fixture.app.world_mut().spawn((
            Name::new("Replacement fixture"),
            vmux_ecs::profile::ActiveProfile(vmux_ecs::profile::Profile::current()),
            vmux_ecs::profile::ProfileDirectories(ProfilePaths::current()),
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            fixture.app.update();
            if fixture
                .app
                .world_mut()
                .query::<&Package>()
                .iter(fixture.app.world())
                .any(|package| {
                    package.name.as_str() == "installed-tool" && package.source_id.ends_with("@1")
                })
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "replacement profile did not reload canonical catalog"
            );
        }
        let observation = fixture.observe();
        assert_eq!(
            fixture.items(observation)["installed-tool"].0,
            ToolStatus::Installed
        );
    }
}
