use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{ChildOf, Commands, Component, Entity, Name, On, Query, Res, With};
use bevy_tasks::IoTaskPool;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{BlockingRuntime, BlockingTaskSpawned};

use super::super::*;
use crate::catalog::{Catalog, Item, ItemData};
use crate::state::{OperationKind, Provider, Status, ToolsSnapshot};
use crate::storage::WriteSpec;

#[derive(Component)]
struct FixtureProvider;

#[derive(Component)]
struct FixtureReadOutcome(Result<(), String>);

struct FixtureObservationPlugin;

impl Plugin for FixtureObservationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_job::BlockingTaskPlugin::<FixtureReadOutcome>::default())
            .add_observer(observe_fixture)
            .add_systems(Update, receive_fixture.in_set(ToolTaskSet::Start));
    }
}

fn observe_fixture(
    trigger: On<crate::observation::ObserveProviderRequest>,
    providers: Query<(), With<FixtureProvider>>,
    observations: Query<&ChildOf, With<crate::observation::Observation>>,
    scans: Query<&Store, With<Scan>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers.contains(request.entity) {
        return;
    }
    let store = scans
        .get(observations.get(request.observation).unwrap().parent())
        .unwrap();
    let root = store.paths.root();
    commands
        .entity(request.observation)
        .insert(crate::observation::Accepted);
    let _ = BlockingTaskSpawned::from((
        &*runtime,
        wake.as_deref(),
        &mut commands,
        request.observation,
        vmux_job::Lane::Short,
        move |_| {
            std::fs::write(root.join("started"), "").unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while root.join("hold").exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "fixture observation timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            if root.join("fail").exists() {
                return FixtureReadOutcome(Err("fixture provider failed".into()));
            }
            FixtureReadOutcome(Ok(()))
        },
    ))
    .0;
}

fn receive_fixture(
    results: Query<(
        Entity,
        &ScanProvider,
        Option<&FixtureReadOutcome>,
        Option<&vmux_job::BlockingTaskFailed<FixtureReadOutcome>>,
        &OperationState,
    )>,
    mut commands: Commands,
) {
    for (entity, provider, outcome, failed, state) in &results {
        if *state != OperationState::Running {
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).remove::<(
            FixtureReadOutcome,
            vmux_job::BlockingTaskFailed<FixtureReadOutcome>,
        )>();
        if let Err(error) = result {
            commands
                .entity(entity)
                .insert(crate::observation::Finished { error: Some(error) });
            continue;
        }
        let operations = match provider.id.id() {
            "dotfiles" => vec![OperationKind::Link, OperationKind::Unlink],
            "mcp" => vec![OperationKind::Forget],
            _ => vec![OperationKind::Uninstall],
        };
        let item = commands
            .spawn((
                ChildOf(entity),
                crate::observation::ObservedTool::new(
                    "observed".into(),
                    "Observed".into(),
                    Some("1".into()),
                    Some("fixture.svg".into()),
                    String::new(),
                    Status::Installed,
                    operations,
                ),
            ))
            .id();
        if !matches!(provider.id.id(), "dotfiles" | "mcp") {
            commands.entity(item).insert((
                crate::observation::Package,
                crate::observation::Removable(true),
            ));
        }
        commands
            .entity(entity)
            .insert(crate::observation::Finished { error: None });
    }
}

struct InventoryFixture {
    app: App,
    directory: tempfile::TempDir,
    registry: Entity,
    provider: Entity,
}

impl InventoryFixture {
    fn new(source: &str, hold: bool, provider: &str) -> Self {
        IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path(), directory.path());
        std::fs::create_dir_all(store.paths.root()).unwrap();
        std::fs::write(store.paths.manifest_path(), source).unwrap();
        if hold {
            std::fs::write(store.paths.root().join("hold"), "").unwrap();
        }
        let mut app = App::new();
        app.add_plugins((
            vmux_job::JobsPlugin,
            crate::ToolRuntimePlugin,
            FixtureObservationPlugin,
        ));
        let registry = app
            .world_mut()
            .spawn((
                Name::new("Fixture tool registry"),
                Registry::default(),
                Catalog::default(),
                store,
                ToolsManifest::default(),
                Sequence::default(),
            ))
            .id();
        let provider = app
            .world_mut()
            .spawn((
                ProviderId(Provider::new(provider)),
                FixtureProvider,
                crate::observation::Handler,
            ))
            .id();
        app.world_mut().trigger(RefreshRequest {
            entity: registry,
            refresh_catalogs: false,
        });
        app.update();
        Self {
            app,
            directory,
            registry,
            provider,
        }
    }

    fn scan(&mut self) -> Entity {
        self.app
            .world_mut()
            .query_filtered::<Entity, With<Scan>>()
            .single(self.app.world())
            .unwrap()
    }

    fn wait_started(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.directory.path().join("tools/started").exists() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "fixture scan did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn drain(&mut self, entity: Entity) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.app.world().get_entity(entity).is_ok() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "fixture scan did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn snapshot(&mut self) -> ToolsSnapshot {
        let mut query = self
            .app
            .world_mut()
            .query_filtered::<ItemData, With<Item>>();
        let items: Vec<(u32, crate::state::Item)> = query
            .iter(self.app.world())
            .filter(|row| row.11.parent() == self.registry)
            .map(
                |(_, p, id, name, order, version, icon, detail, status, ops, managed, _)| {
                    (
                        order.0,
                        crate::state::Item::from((
                            p, id, name, version, icon, detail, status, ops, managed,
                        )),
                    )
                },
            )
            .collect();
        let catalog = self.app.world().get::<Catalog>(self.registry).unwrap();
        ToolsSnapshot::from((catalog, items.as_slice()))
    }
}

struct ScanWake {
    output: std::sync::mpsc::SyncSender<()>,
    source: JobWake,
}

impl std::task::Wake for ScanWake {
    fn wake(self: std::sync::Arc<Self>) {
        self.source.0.wake_by_ref();
        let _ = self.output.try_send(());
    }

    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.source.0.wake_by_ref();
        let _ = self.output.try_send(());
    }
}

#[test]
fn completed_provider_observation_wakes_the_next_inventory_step() {
    IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(2).build());
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(directory.path(), directory.path());
    std::fs::create_dir_all(store.paths.root()).unwrap();
    std::fs::write(store.paths.manifest_path(), "(version: 1)\n").unwrap();
    std::fs::write(store.paths.root().join("hold"), "").unwrap();
    let (sender, receiver) = std::sync::mpsc::sync_channel(32);
    let mut app = App::new();
    app.add_plugins((
        vmux_job::JobsPlugin,
        crate::ToolRuntimePlugin,
        FixtureObservationPlugin,
    ));
    let source = app
        .world()
        .get_resource::<JobWake>()
        .cloned()
        .unwrap_or_else(|| JobWake(std::task::Waker::noop().clone()));
    app.insert_resource(JobWake(std::task::Waker::from(std::sync::Arc::new(
        ScanWake {
            output: sender,
            source,
        },
    ))));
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
    for provider in ["alpha", "beta"] {
        app.world_mut().spawn((
            ProviderId(Provider::new(provider)),
            FixtureProvider,
            crate::observation::Handler,
        ));
    }
    app.world_mut().trigger(RefreshRequest {
        entity: registry,
        refresh_catalogs: false,
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !store.paths.root().join("started").exists() {
        app.update();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    while receiver.try_recv().is_ok() {}
    std::fs::remove_file(store.paths.root().join("hold")).unwrap();
    while !app.world().get::<Catalog>(registry).unwrap().loaded {
        receiver
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("completed observation must wake its continuation");
        app.update();
        assert!(std::time::Instant::now() < deadline);
    }
    assert!(
        !app.world()
            .get::<Store>(registry)
            .unwrap()
            .execution
            .is_busy()
    );
}

#[test]
fn inventory_management_uses_dotfile_and_mcp_declarations_without_package_adoption() {
    for (provider, source, managed, operations) in [
        (
            "dotfiles",
            "(version: 1, dotfiles: (packages: [\"observed\"]))\n",
            true,
            vec![OperationKind::Link, OperationKind::Unlink],
        ),
        (
            "dotfiles",
            "(version: 1)\n",
            false,
            vec![OperationKind::Link],
        ),
        ("mcp", "(version: 1)\n", false, Vec::new()),
    ] {
        let mut fixture = InventoryFixture::new(source, false, provider);
        let scan = fixture.scan();
        fixture.drain(scan);
        let snapshot = fixture.snapshot();
        let item = &snapshot.categories[0].items[0];
        assert_eq!(item.managed, managed, "{provider}");
        assert_eq!(item.operations, operations, "{provider}");
        assert!(snapshot.error.is_empty(), "{provider}");
    }
}

#[test]
fn inventory_commits_observed_packages_after_read_and_preserves_existing_declarations() {
    let mut fixture = InventoryFixture::new(
        "(version: 1, packages: {\"fixture\": [\"existing\"]})\n",
        false,
        "fixture",
    );
    let scan = fixture.scan();
    fixture.drain(scan);
    let store = fixture.app.world().get::<Store>(fixture.registry).unwrap();
    let saved = ToolsManifest::read(&store.paths.manifest_path()).unwrap();
    assert!(
        saved
            .packages
            .get("fixture")
            .is_some_and(|packages| packages.iter().any(|package| package == "existing"))
    );
    assert!(
        saved
            .packages
            .get("fixture")
            .is_some_and(|packages| packages.iter().any(|package| package == "observed"))
    );
    assert!(store.execution.lease().is_some());
    assert!(
        fixture
            .app
            .world()
            .get::<ToolsManifest>(fixture.registry)
            .unwrap()
            .packages
            .get("fixture")
            .is_some_and(|packages| packages.iter().any(|package| package == "observed"))
    );
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.installed, 1);
    assert!(snapshot.categories[0].items[0].managed);
    assert!(snapshot.error.is_empty());
}

#[test]
fn obsolete_inventory_results_cannot_save_or_transfer_to_replacement_owners() {
    for interruption in ["generation", "store", "registry", "provider", "cancel"] {
        let source = "(version: 1, packages: {\"fixture\": [\"existing\"]})\n";
        let mut fixture = InventoryFixture::new(source, true, "fixture");
        let scan = fixture.scan();
        fixture.wait_started();
        let store = fixture
            .app
            .world()
            .get::<Store>(fixture.registry)
            .unwrap()
            .clone();
        assert!(store.execution.lease().is_none());
        match interruption {
            "generation" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<Registry>(fixture.registry)
                    .unwrap()
                    .generation += 1;
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(Store::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            "registry" => {
                fixture.app.world_mut().despawn(fixture.registry);
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(scan)
                    .insert(OperationState::Canceled);
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        assert!(store.execution.lease().is_none(), "{interruption}");
        std::fs::remove_file(store.paths.root().join("hold")).unwrap();
        fixture.drain(scan);
        assert_eq!(
            std::fs::read_to_string(store.paths.manifest_path()).unwrap(),
            source,
            "{interruption}"
        );
        assert!(store.execution.lease().is_some(), "{interruption}");
        if let Some(manifest) = fixture.app.world().get::<ToolsManifest>(fixture.registry) {
            assert!(
                !manifest
                    .packages
                    .get("fixture")
                    .is_some_and(|packages| packages.iter().any(|package| package == "observed")),
                "{interruption}"
            );
        }
    }
}

#[test]
fn unreadable_inventory_never_overwrites_configuration_or_claims_managed_packages() {
    let source = "invalid = [";
    let mut fixture = InventoryFixture::new(source, false, "fixture");
    let scan = fixture.scan();
    fixture.drain(scan);
    let store = fixture.app.world().get::<Store>(fixture.registry).unwrap();
    assert_eq!(
        std::fs::read_to_string(store.paths.manifest_path()).unwrap(),
        source
    );
    let snapshot = fixture.snapshot();
    assert!(!snapshot.error.is_empty());
    let item = &snapshot.categories[0].items[0];
    assert!(!item.managed);
    assert!(item.operations.contains(&OperationKind::Adopt));
}

#[test]
fn failed_inventory_providers_cannot_commit_partial_manifest_changes() {
    let source = "(version: 1)\n";
    let mut fixture = InventoryFixture::new(source, true, "fixture");
    let scan = fixture.scan();
    fixture.wait_started();
    let store = fixture
        .app
        .world()
        .get::<Store>(fixture.registry)
        .unwrap()
        .clone();
    std::fs::write(store.paths.root().join("fail"), "").unwrap();
    std::fs::remove_file(store.paths.root().join("hold")).unwrap();
    fixture.drain(scan);
    assert_eq!(
        std::fs::read_to_string(store.paths.manifest_path()).unwrap(),
        source
    );
    assert!(
        !fixture
            .app
            .world()
            .get::<ToolsManifest>(fixture.registry)
            .unwrap()
            .packages
            .get("fixture")
            .is_some_and(|packages| packages.iter().any(|package| package == "observed"))
    );
    let snapshot = fixture.snapshot();
    assert!(snapshot.error.contains("fixture provider failed"));
    assert!(snapshot.categories.is_empty());
}

#[test]
fn queued_inventory_writes_refuse_cancellation_and_drain_before_releasing_the_store_lease() {
    for interruption in ["generation", "registry", "provider", "store", "cancel"] {
        let mut fixture = InventoryFixture::new("(version: 1)\n", false, "fixture");
        let scan = fixture.scan();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while fixture.app.world().get::<WriteSpec>(scan).is_none() {
            fixture.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "scan did not request a write"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let store = fixture
            .app
            .world()
            .get::<Store>(fixture.registry)
            .unwrap()
            .clone();
        assert!(store.execution.lease().is_none(), "{interruption}");
        match interruption {
            "generation" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<Registry>(fixture.registry)
                    .unwrap()
                    .generation += 1;
            }
            "registry" => {
                fixture.app.world_mut().despawn(fixture.registry);
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(Store::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(scan)
                    .insert(OperationState::Canceled);
            }
            _ => unreachable!(),
        }
        fixture.drain(scan);
        assert!(store.execution.lease().is_some(), "{interruption}");
        if let Some(manifest) = fixture.app.world().get::<ToolsManifest>(fixture.registry) {
            assert!(
                !manifest
                    .packages
                    .get("fixture")
                    .is_some_and(|packages| packages.iter().any(|package| package == "observed")),
                "{interruption}"
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<Registry>(fixture.registry)
                    .unwrap()
                    .dirty
            );
        }
        let saved = ToolsManifest::read(&store.paths.manifest_path()).unwrap();
        assert_eq!(
            saved
                .packages
                .get("fixture")
                .is_some_and(|packages| packages.iter().any(|package| package == "observed")),
            interruption != "cancel",
            "{interruption}"
        );
    }
}
