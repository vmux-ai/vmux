use std::collections::BTreeSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState};
use vmux_job::WorkerTaskFailed;
use vmux_os::installer::package_path::PackageName;
use vmux_os::installer::store::Receipt;
use vmux_profile::{ActiveProfileQuery, Paths};
use vmux_tool::ProviderId;
use vmux_tool::io::{ReadDirectory, ReadDirectoryOutcome, ReadFile, ReadFileOutcome};
use vmux_tool::observation::{
    Accepted, Detail, Finished, Icon, Id, Item, Observation, ObserveProviderRequest,
    ObservedPackage, ObservedTool, Operations, Package, Removable, Status as ObservedStatus,
    Version,
};
use vmux_tool::state::Status;

use super::registry::{Catalog, RefreshRequest, RegistryAgent};

pub(super) struct AcpInventoryPlugin;

impl Plugin for AcpInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(observe)
            .configure_sets(
                Update,
                (Phase::Read, Phase::Publish)
                    .chain()
                    .in_set(vmux_ecs::ToolOperationSet::Observe),
            )
            .add_systems(
                Update,
                (directories, receipts, publish_receipts)
                    .chain()
                    .in_set(Phase::Read),
            )
            .add_systems(
                Update,
                (ApplyDeferred, publish).chain().in_set(Phase::Publish),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Read,
    Publish,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Listing;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Reading;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReadDone;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReceiptsPublished;
#[derive(Component)]
struct Expected(PackageName);
#[derive(Component)]
struct WaitingCatalog(u64);

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<&ProviderId>,
    observations: Query<&OperationState, With<Observation>>,
    catalogs: Query<&Catalog>,
    profiles: Query<ActiveProfileQuery>,
    mut refresh: MessageWriter<RefreshRequest>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers
        .get(request.entity)
        .is_ok_and(|provider| provider.0.0 == "acp")
        || observations.get(request.observation).ok() != Some(&OperationState::Running)
    {
        return;
    }
    let Ok(catalog) = catalogs.single() else {
        commands.entity(request.observation).insert((
            Accepted,
            Finished {
                error: Some("ACP registry is unavailable".into()),
            },
        ));
        return;
    };
    let path = profiles
        .single()
        .ok()
        .map(|current| current.directories.0.data.join("agents"))
        .unwrap_or_else(|| Paths::from(()).data.join("agents"))
        .join("packages");
    let mut observation = commands.entity(request.observation);
    observation.insert((Accepted, Listing, ReadDirectory { path, limit: 4096 }));
    if request.refresh_catalogs {
        observation.insert(WaitingCatalog(catalog.revision));
        refresh.write(RefreshRequest);
    }
}

fn directories(
    requests: Populated<
        (
            Entity,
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
    mut commands: Commands,
) {
    for (entity, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(
                Listing,
                ReadDirectoryOutcome,
                WorkerTaskFailed<ReadDirectoryOutcome>,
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
                error: Some("ACP package root is not a directory".into()),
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
            let Ok(name) = PackageName::try_from(name) else {
                continue;
            };
            commands.spawn((
                Name::new("ACP package receipt"),
                Expected(name),
                ChildOf(entity),
                EntityTarget::<Observation>::new(entity),
                OperationRetained,
                OperationBundle::named("acp.receipt").running(),
                ReadFile {
                    path: entry.path.join("vmux-receipt.json"),
                    limit: 1024 * 1024,
                },
            ));
        }
    }
}

fn receipts(
    requests: Populated<
        (
            Entity,
            &Expected,
            &OperationState,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        (
            Without<ReadDone>,
            Or<(
                With<ReadFileOutcome>,
                With<WorkerTaskFailed<ReadFileOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, expected, state, outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ReadFileOutcome, WorkerTaskFailed<ReadFileOutcome>)>()
            .insert((ReadDone, OperationState::Succeeded));
        let bytes = match outcome {
            Some(ReadFileOutcome(Ok(bytes))) => bytes.0.as_ref(),
            _ => None,
        };
        if let Some(bytes) = bytes
            && let Ok(receipt) = serde_json::from_slice::<Receipt>(bytes)
            && receipt.name == expected.0
            && receipt.source_id.starts_with("acp:")
        {
            commands.entity(entity).insert(receipt);
        }
    }
}

fn publish_receipts(
    observations: Query<
        (Entity, &OperationState, Option<&WaitingCatalog>),
        (With<Reading>, Without<ReceiptsPublished>, Without<Finished>),
    >,
    pending: Query<(&ChildOf, Has<ReadDone>), With<Expected>>,
    receipts: Query<(&Receipt, &ChildOf)>,
    catalogs: Query<(Entity, &Catalog)>,
    agents: Query<(&RegistryAgent, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    let Ok((catalog_entity, catalog)) = catalogs.single() else {
        return;
    };
    for (entity, state, waiting) in &observations {
        if *state != OperationState::Running
            || !catalog.ready
            || waiting.is_some_and(|waiting| catalog.revision <= waiting.0)
            || pending
                .iter()
                .any(|(parent, done)| parent.parent() == entity && !done)
        {
            continue;
        }
        for (receipt, parent) in &receipts {
            if parent.parent() != entity {
                continue;
            }
            let agent = agents.iter().find_map(|(agent, owner)| {
                (owner.is_none_or(|owner| owner.parent() == catalog_entity)
                    && agent.id == receipt.name.as_ref())
                .then_some(agent)
            });
            let latest = agent.and_then(|agent| agent.version.as_ref());
            let status = if receipt.version.is_some()
                && latest.is_some()
                && receipt.version.as_ref() != latest
            {
                Status::Outdated
            } else {
                Status::Installed
            };
            let name = agent
                .map(|agent| agent.name.as_str())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| receipt.name.as_ref())
                .to_string();
            let detail = agent
                .and_then(|agent| agent.description.clone())
                .unwrap_or_else(|| "ACP agent".into());
            commands.spawn((
                ObservedPackage {
                    tool: ObservedTool {
                        id: Id(receipt.name.to_string()),
                        name: Name::new(name),
                        version: Version(receipt.version.clone()),
                        icon: Icon(agent.and_then(|agent| agent.icon.clone())),
                        detail: Detail(detail),
                        status: ObservedStatus(status),
                        operations: Operations(Vec::new()),
                        item: Item,
                    },
                    removable: Removable(true),
                    package: Package,
                },
                ChildOf(entity),
            ));
        }
        commands.entity(entity).insert(ReceiptsPublished);
    }
}

fn publish(
    observations: Query<
        (Entity, &OperationState),
        (With<Reading>, With<ReceiptsPublished>, Without<Finished>),
    >,
    receipts: Query<(&Receipt, &ChildOf)>,
    catalogs: Query<(Entity, &Catalog)>,
    agents: Query<(&RegistryAgent, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    let Ok((catalog_entity, _)) = catalogs.single() else {
        return;
    };
    for (entity, state) in &observations {
        if *state != OperationState::Running {
            continue;
        }
        let mut installed = BTreeSet::new();
        for (receipt, parent) in &receipts {
            if parent.parent() == entity {
                installed.insert(receipt.name.as_ref());
            }
        }
        for (agent, owner) in &agents {
            if owner.is_some_and(|owner| owner.parent() != catalog_entity)
                || installed.contains(agent.id.as_str())
                || PackageName::try_from(agent.id.as_str()).is_err()
                || !bool::from(&agent.distribution)
            {
                continue;
            }
            let name = if agent.name.trim().is_empty() {
                agent.id.clone()
            } else {
                agent.name.clone()
            };
            let detail = agent
                .description
                .clone()
                .unwrap_or_else(|| "ACP agent".into());
            commands.spawn((
                ObservedPackage {
                    tool: ObservedTool {
                        id: Id(agent.id.clone()),
                        name: Name::new(name),
                        version: Version(agent.version.clone()),
                        icon: Icon(agent.icon.clone()),
                        detail: Detail(detail),
                        status: ObservedStatus(Status::Available),
                        operations: Operations(Vec::new()),
                        item: Item,
                    },
                    removable: Removable(false),
                    package: Package,
                },
                ChildOf(entity),
            ));
        }
        commands.entity(entity).insert(Finished { error: None });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::acp::registry::{Distribution, PackageDist};
    use vmux_tool::io::{DirectoryEntries, DirectoryEntry, FileBytes};
    use vmux_tool::observation::{
        Detail, Icon, Id, Item, Removable, Status as ObservedStatus, Version,
    };
    use vmux_tool::state::Provider;

    #[derive(Resource)]
    struct FixtureInputs {
        directory: tempfile::TempDir,
    }

    struct FixtureIoPlugin;

    impl Plugin for FixtureIoPlugin {
        fn build(&self, app: &mut App) {
            app.add_observer(fake_directories).add_observer(fake_files);
        }
    }

    fn fake_directories(
        trigger: On<Add<ReadDirectory>>,
        requests: Query<Entity, With<ReadDirectory>>,
        inputs: Res<FixtureInputs>,
        mut commands: Commands,
    ) {
        let entity = trigger.event_target();
        if !requests.contains(entity) {
            return;
        }
        let entry = DirectoryEntry {
            name: "gemini".into(),
            path: inputs.directory.path().join("gemini"),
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
                is_directory: true,
                entries: vec![entry],
            })));
    }

    fn fake_files(trigger: On<Add<ReadFile>>, requests: Query<&ReadFile>, mut commands: Commands) {
        let entity = trigger.event_target();
        let Ok(request) = requests.get(entity) else {
            return;
        };
        let bytes = request
            .path
            .file_name()
            .is_some_and(|name| name == "vmux-receipt.json")
            .then(|| {
                br#"{"name":"gemini","version":"0.63.0","source_id":"acp:gemini","bin":{}}"#
                    .to_vec()
            });
        commands
            .entity(entity)
            .remove::<ReadFile>()
            .insert(ReadFileOutcome(Ok(FileBytes(bytes))));
    }

    #[test]
    fn observation_publishes_installed_receipts_and_available_registry_agents() {
        let mut app = App::new();
        app.insert_resource(FixtureInputs {
            directory: tempfile::tempdir().unwrap(),
        })
        .add_plugins((AcpInventoryPlugin, FixtureIoPlugin))
        .add_message::<RefreshRequest>();

        let mut catalog = Catalog::new();
        catalog.ready = true;
        catalog.revision = 1;
        let catalog_entity = app.world_mut().spawn(catalog).id();
        app.world_mut().spawn((
            RegistryAgent {
                id: "gemini".into(),
                name: "Gemini CLI".into(),
                version: Some("0.71.1".into()),
                description: Some("Google's official CLI for Gemini".into()),
                icon: Some("https://cdn.example/gemini.svg".into()),
                distribution: Distribution {
                    npx: Some(PackageDist {
                        package: "@google/gemini-cli@0.71.1".into(),
                        args: vec!["--acp".into()],
                        env: Default::default(),
                    }),
                    ..Default::default()
                },
            },
            ChildOf(catalog_entity),
        ));
        app.world_mut().spawn((
            RegistryAgent {
                id: "goose".into(),
                name: "Goose".into(),
                version: Some("1.2.0".into()),
                description: Some("Open-source coding agent".into()),
                icon: Some("https://cdn.example/goose.svg".into()),
                distribution: Distribution {
                    npx: Some(PackageDist {
                        package: "goose-acp@1.2.0".into(),
                        args: Vec::new(),
                        env: Default::default(),
                    }),
                    ..Default::default()
                },
            },
            ChildOf(catalog_entity),
        ));
        app.world_mut().spawn((
            RegistryAgent {
                id: "unsupported".into(),
                name: "Unsupported".into(),
                version: Some("0.1.0".into()),
                description: Some("No host distribution".into()),
                icon: None,
                distribution: Distribution::default(),
            },
            ChildOf(catalog_entity),
        ));

        let provider = app.world_mut().spawn(ProviderId(Provider::new("acp"))).id();
        let observation = app
            .world_mut()
            .spawn((
                Observation,
                OperationBundle::try_new("tool.provider.observe")
                    .unwrap()
                    .running(),
            ))
            .id();
        app.world_mut().trigger(ObserveProviderRequest {
            entity: provider,
            observation,
            refresh_catalogs: false,
        });

        for _ in 0..8 {
            if app.world().get::<Finished>(observation).is_some() {
                break;
            }
            app.update();
        }

        assert_eq!(
            app.world().get::<Finished>(observation).unwrap().error,
            None
        );
        let mut observed = app
            .world_mut()
            .query_filtered::<(
                &ChildOf,
                &Id,
                &Name,
                &Version,
                &Icon,
                &Detail,
                &ObservedStatus,
                &Removable,
            ), With<Item>>()
            .iter(app.world())
            .filter(|(parent, ..)| parent.parent() == observation)
            .map(|(_, id, name, version, icon, detail, status, removable)| {
                (
                    id.0.clone(),
                    name.as_str().to_string(),
                    version.0.clone(),
                    icon.0.clone(),
                    detail.0.clone(),
                    status.0,
                    removable.0,
                )
            })
            .collect::<Vec<_>>();
        observed.sort_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(
            observed,
            vec![
                (
                    "gemini".to_string(),
                    "Gemini CLI".to_string(),
                    Some("0.63.0".to_string()),
                    Some("https://cdn.example/gemini.svg".to_string()),
                    "Google's official CLI for Gemini".to_string(),
                    Status::Outdated,
                    true,
                ),
                (
                    "goose".to_string(),
                    "Goose".to_string(),
                    Some("1.2.0".to_string()),
                    Some("https://cdn.example/goose.svg".to_string()),
                    "Open-source coding agent".to_string(),
                    Status::Available,
                    false,
                ),
            ]
        );
    }
}
