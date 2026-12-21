use super::super::package;
use super::super::registry::{Distribution, PackageDist};
use super::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Add, Entity, Name, On, ResMut, Resource};
use vmux_artifact::package_path::PackageName;
use vmux_artifact::store::PackageStore;
use vmux_ecs::profile::{ActiveProfile, Profile, ProfileDirectories, ProfilePaths};
use vmux_ecs::{Operation, OperationRetained};
use vmux_tool::state::ToolAdoptRequest;
use vmux_tool::{ToolOperationFailed, ToolOperationSucceeded};

#[derive(Resource, Default)]
struct Effects {
    native: Vec<Entity>,
    configured: Vec<Entity>,
}

struct FixtureIoPlugin;

impl Plugin for FixtureIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(native).add_observer(configuration);
    }
}

fn native(trigger: On<Add<package::Request>>, mut effects: ResMut<Effects>) {
    let entity = trigger.event_target();
    effects.native.push(entity);
}

fn configuration(
    trigger: On<Add<ToolOperationRequest<ToolAdoptRequest>>>,
    mut effects: ResMut<Effects>,
) {
    effects.configured.push(trigger.event_target());
}

struct IoGate {
    release: Vec<std::sync::mpsc::Sender<()>>,
    tasks: Vec<bevy_tasks::Task<()>>,
    _owner: std::sync::MutexGuard<'static, ()>,
}

static IO_GATES: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct WakeChannel(std::sync::mpsc::SyncSender<()>);

impl std::task::Wake for WakeChannel {
    fn wake(self: std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }
    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

impl IoGate {
    fn new() -> Self {
        let owner = IO_GATES.lock().unwrap_or_else(|poison| poison.into_inner());
        let pool = bevy_tasks::IoTaskPool::get();
        let (started, entered) = std::sync::mpsc::channel();
        let mut release = Vec::new();
        let mut tasks = Vec::new();
        for _ in 0..pool.thread_num() {
            let (sender, wait) = std::sync::mpsc::channel();
            let started = started.clone();
            tasks.push(pool.spawn(async move {
                started.send(()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            }));
            release.push(sender);
        }
        for _ in 0..pool.thread_num() {
            entered
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap();
        }
        Self {
            release,
            tasks,
            _owner: owner,
        }
    }
}

impl Drop for IoGate {
    fn drop(&mut self) {
        for sender in &self.release {
            let _ = sender.send(());
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.tasks.iter().any(|task| !task.is_finished()) {
            assert!(
                std::time::Instant::now() < deadline,
                "fixture IO did not drain"
            );
            std::thread::yield_now();
        }
    }
}

struct Fixture {
    app: App,
    profile: Entity,
    catalog: Entity,
    operation: Entity,
    provider: Entity,
    store: ToolStore,
    gate: Option<IoGate>,
    _directory: tempfile::TempDir,
}

#[cfg(test)]
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut app = App::new();
        app.init_resource::<Effects>().add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_tool::ToolRuntimePlugin,
            vmux_artifact::activation::PackageActivationPlugin,
            package::PackagePreparationPlugin,
            AcpToolPlugin,
            FixtureIoPlugin,
        ));
        let gate = IoGate::new();
        let paths = ProfilePaths::at(Profile::named("test"), directory.path().join("data"));
        let agents = paths.agents();
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "darwin-arm64",
            ("macos", "x86_64") => "darwin-x64",
            ("linux", "aarch64") => "linux-arm64",
            ("linux", "x86_64") => "linux-x64",
            _ => panic!("native ACP fixture requires supported platform"),
        };
        let node = agents
            .join("packages/node")
            .join(format!("node-v22.24.0-{target}"));
        std::fs::create_dir_all(node.join("bin")).unwrap();
        std::fs::create_dir_all(node.join("lib/node_modules/npm/bin")).unwrap();
        std::fs::write(node.join("bin/node"), b"fixture node").unwrap();
        std::fs::write(
            node.join("lib/node_modules/npm/bin/npx-cli.js"),
            b"fixture npx",
        )
        .unwrap();
        let profile = app
            .world_mut()
            .spawn((
                Name::new("Test"),
                ActiveProfile(Profile::named("test")),
                ProfileDirectories(paths),
            ))
            .id();
        let captured = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        let mut manifest = vmux_tool::ToolsManifest::default();
        vmux_tool::ToolsManifestMut(&mut manifest).set_package("other", "preserved", true);
        vmux_tool::ToolsManifestOps(&manifest)
            .write_to(&vmux_tool::ToolStoreOps(&captured).manifest_path())
            .unwrap();
        let store = app.world_mut().spawn(captured.clone()).id();
        let provider = app
            .world_mut()
            .spawn((
                ToolProviderId(vmux_tool::state::ToolProvider::new("acp")),
                vmux_tool::observation::PackageProvider,
            ))
            .id();
        let mut catalog = Catalog::new();
        catalog.revision = 1;
        catalog.ready = true;
        let catalog = app
            .world_mut()
            .spawn((
                catalog,
                CatalogSource {
                    url: "https://example.invalid/registry".into(),
                    cache: agents.join("registry.json"),
                    profile: Some(profile),
                },
            ))
            .id();
        app.world_mut().spawn(crate::policy::AcpRegistryPolicy {
            url: "https://example.invalid/registry".into(),
        });
        app.world_mut().spawn((
            RegistryAgent {
                id: "agent".into(),
                name: "Agent".into(),
                version: Some("1".into()),
                description: None,
                icon: None,
                distribution: Distribution {
                    binary: None,
                    npx: Some(PackageDist {
                        package: "agent".into(),
                        args: Vec::new(),
                        env: Default::default(),
                    }),
                    uvx: None,
                },
            },
            ChildOf(catalog),
        ));
        let operation = app
            .world_mut()
            .spawn((
                Operation::bundle("test.acp.tool").unwrap(),
                ToolOperationRequest(ToolInstallRequest {
                    provider: vmux_tool::state::ToolProvider::new("acp"),
                    id: "agent".into(),
                }),
                ToolStoreTarget::new(store),
                ToolProviderTarget::new(provider),
            ))
            .id();
        Self {
            app,
            profile,
            catalog,
            operation,
            provider,
            store: captured,
            gate: Some(gate),
            _directory: directory,
        }
    }

    fn notifications(&mut self) -> std::sync::mpsc::Receiver<()> {
        let (wake, events) = std::sync::mpsc::sync_channel(64);
        self.app
            .insert_resource(vmux_ecs::JobWake(std::task::Waker::from(
                std::sync::Arc::new(WakeChannel(wake)),
            )));
        events
    }

    fn configured(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.app.world().resource::<Effects>().configured.is_empty() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "configuration was not requested"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        for _ in 0..3 {
            self.app.update();
        }
    }

    fn finish(&mut self) {
        self.gate.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.app.world().get::<Selection>(self.operation).is_some() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "ACP operation did not retire"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn acp_tool_success_waits_for_typed_configuration_commit() {
    let mut fixture = Fixture::new();
    fixture.configured();
    assert_eq!(fixture.app.world().resource::<Effects>().native.len(), 1);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(fixture.operation)
            .is_none()
    );
    assert!(
        !vmux_tool::ToolsManifestOps(
            &vmux_tool::ToolsManifest::read(
                &vmux_tool::ToolStoreOps(&fixture.store).manifest_path()
            )
            .unwrap()
        )
        .contains("acp", "agent")
    );
    fixture.finish();
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(fixture.operation)
            .is_some()
    );
    let committed =
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap();
    assert!(vmux_tool::ToolsManifestOps(&committed).contains("acp", "agent"));
    assert!(vmux_tool::ToolsManifestOps(&committed).contains("other", "preserved"));
}

#[test]
fn queued_tool_changes_refuse_replaced_profiles_or_catalogs() {
    for change_profile in [true, false] {
        let mut fixture = Fixture::new();
        fixture.configured();
        if change_profile {
            let profile = fixture
                .app
                .world()
                .get::<ActiveProfile>(fixture.profile)
                .unwrap()
                .clone();
            let paths = fixture
                .app
                .world()
                .get::<ProfileDirectories>(fixture.profile)
                .unwrap()
                .clone();
            fixture.app.world_mut().despawn(fixture.profile);
            fixture
                .app
                .world_mut()
                .spawn((Name::new("Replacement"), profile, paths));
        } else {
            fixture
                .app
                .world_mut()
                .get_mut::<Catalog>(fixture.catalog)
                .unwrap()
                .revision += 1;
        }
        fixture.finish();
        assert!(
            !vmux_tool::ToolsManifestOps(
                &vmux_tool::ToolsManifest::read(
                    &vmux_tool::ToolStoreOps(&fixture.store).manifest_path()
                )
                .unwrap()
            )
            .contains("acp", "agent")
        );
        assert_eq!(
            fixture.app.world().get::<OperationState>(fixture.operation),
            Some(&OperationState::Canceled)
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(fixture.operation)
                .is_none()
        );
    }
}

#[test]
fn configuration_failure_preserves_manifest_and_refuses_outer_success() {
    let mut fixture = Fixture::new();
    fixture.configured();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    std::fs::create_dir_all(vmux_tool::ToolStoreOps(&fixture.store).brewfile_path()).unwrap();
    fixture.finish();
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(fixture.operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(fixture.operation)
            .is_none()
    );
    for child in &fixture.app.world().resource::<Effects>().configured {
        assert!(fixture.app.world().get_entity(*child).is_err());
    }
}

#[test]
fn configuration_commit_and_retirement_complete_from_native_wakes() {
    let mut fixture = Fixture::new();
    let events = fixture.notifications();
    fixture.configured();
    while events.try_recv().is_ok() {}
    fixture.gate.take();
    while fixture
        .app
        .world()
        .get::<Selection>(fixture.operation)
        .is_some()
    {
        events.recv_timeout(std::time::Duration::from_secs(3)).expect("configuration commit/drain must wake its next frame without another input or timer");
        while events.try_recv().is_ok() {}
        fixture.app.update();
    }
    assert!(
        vmux_tool::ToolsManifestOps(
            &vmux_tool::ToolsManifest::read(
                &vmux_tool::ToolStoreOps(&fixture.store).manifest_path()
            )
            .unwrap()
        )
        .contains("acp", "agent")
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(fixture.operation)
            .is_some()
    );
}

#[test]
fn revoked_acp_configuration_preserves_manifest_and_native_lease_until_drain() {
    for interruption in [
        "cancel", "delete", "profile", "catalog", "provider", "input",
    ] {
        let mut fixture = Fixture::new();
        fixture.configured();
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let configuration = fixture.app.world().resource::<Effects>().configured[0];
        assert!(
            fixture
                .app
                .world()
                .get::<package::Lease>(configuration)
                .is_some()
        );
        let agents = fixture
            .app
            .world()
            .get::<ProfileDirectories>(fixture.profile)
            .unwrap()
            .0
            .agents();
        let removal = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.acp.configuration.wait").unwrap(),
                OperationRetained,
                package::RemoveRequest {
                    store: PackageStore::at(agents),
                    name: PackageName::parse("agent").unwrap(),
                },
            ))
            .id();
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.operation)
                    .insert(OperationState::Canceled);
            }
            "delete" => {
                fixture.app.world_mut().despawn(fixture.operation);
            }
            "profile" => {
                fixture.app.world_mut().despawn(fixture.profile);
            }
            "catalog" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<Catalog>(fixture.catalog)
                    .unwrap()
                    .revision += 1;
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "input" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.operation)
                    .insert(ToolOperationRequest(ToolInstallRequest {
                        provider: vmux_tool::state::ToolProvider::new("acp"),
                        id: "replacement".into(),
                    }));
            }
            _ => unreachable!(),
        }
        for _ in 0..3 {
            fixture.app.update();
        }
        assert!(
            fixture.app.world().get_entity(configuration).is_ok(),
            "{interruption}: configuration owner dropped before native drain"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<package::Lease>(configuration)
                .is_some(),
            "{interruption}: physical package lease released before manifest IO drain"
        );
        assert!(
            fixture.app.world().get::<package::Lease>(removal).is_none(),
            "{interruption}: overlapping native mutation overtook manifest drain"
        );
        fixture.gate.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while fixture
            .app
            .world()
            .get::<package::Released>(removal)
            .is_none()
        {
            fixture.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "revoked configuration did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before,
            "{interruption}: revoked configuration mutated the manifest"
        );
        assert!(fixture.app.world().get_entity(configuration).is_err());
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(fixture.operation)
                .is_none()
        );
    }
}
