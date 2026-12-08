use std::os::unix::process::ExitStatusExt;

use bevy::prelude::{App, Commands, Entity, Plugin, Query, Res, Resource, Update};
use vmux_job::{JobRequest, JobResult};

use super::*;
use crate::ToolOperationSucceeded;

struct McpFixture {
    app: App,
    directory: tempfile::TempDir,
    store: ToolStore,
    source: Entity,
    provider: Entity,
}

impl McpFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(directory.path(), directory.path());
        let manifest: ToolsManifest = toml::from_str(
            "version = 1\n[mcp.servers.keep]\ntransport = 'stdio'\ncommand = 'keep'\n[mcp.servers.'-remove']\ntransport = 'stdio'\ncommand = 'remove'\n",
        )
        .unwrap();
        crate::ToolsManifestOps(&manifest)
            .write_to(&crate::ToolStoreOps(&store).manifest_path())
            .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            vmux_feature::manifest::FeaturePlugin::<crate::Feature>::default(),
            crate::ToolRuntimePlugin,
            crate::mcp::McpToolPlugin,
        ));
        let source = app
            .world_mut()
            .spawn((
                crate::tool_inventory::Registry::default(),
                crate::catalog::Catalog::default(),
                store.clone(),
                manifest,
                crate::tool_inventory::Sequence::default(),
            ))
            .id();
        app.update();
        let provider = app
            .world_mut()
            .query::<(Entity, &ToolProviderId)>()
            .iter(app.world())
            .find(|(_, id)| id.0.is("mcp"))
            .unwrap()
            .0;
        Self {
            app,
            directory,
            store,
            source,
            provider,
        }
    }

    fn forget(&mut self) -> Entity {
        self.app
            .world_mut()
            .spawn((
                Operation::bundle("test.mcp.forget").unwrap(),
                ToolStoreTarget::new(self.source),
                ToolProviderTarget::new(self.provider),
                ToolOperationRequest(ToolForgetRequest {
                    provider: ToolProvider::new("mcp"),
                    id: "-remove".into(),
                }),
            ))
            .id()
    }

    fn finish(&mut self, requester: Entity) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            self.app.update();
            let pending = self
                .app
                .world_mut()
                .query::<&Change>()
                .iter(self.app.world())
                .any(|change| change.requester == requester);
            let finished = self.app.world().get_entity(requester).is_err()
                || self
                    .app
                    .world()
                    .get::<ToolOperationFinished>(requester)
                    .is_some()
                || self
                    .app
                    .world()
                    .get::<OperationState>(requester)
                    .is_some_and(|state| {
                        !matches!(state, OperationState::Pending | OperationState::Running)
                    });
            if !pending && finished {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "MCP configuration did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn mcp_forget_commits_configuration_through_the_registered_store_systems() {
    let mut fixture = McpFixture::new();
    let request = fixture.forget();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(request)
            .is_some()
    );
    let manifest: ToolsManifest = toml::from_str(
        &std::fs::read_to_string(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest.mcp.servers.keys().cloned().collect::<Vec<_>>(),
        ["keep"]
    );
    assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn mcp_forget_refuses_cancelled_replaced_and_orphaned_configuration_owners() {
    for interruption in ["cancel", "store", "provider", "requester"] {
        let mut fixture = McpFixture::new();
        let before = std::fs::read(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let blocker = crate::ToolStoreOps(&fixture.store).lease().unwrap();
        let request = fixture.forget();
        fixture.app.update();
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(request)
                    .insert(OperationState::Canceled);
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.source)
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        drop(blocker);
        fixture.finish(request);
        assert_eq!(
            std::fs::read(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before,
            "{interruption}"
        );
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(request)
                .is_none()
        );
    }
}

struct DrainWake(std::sync::mpsc::SyncSender<()>);

impl std::task::Wake for DrainWake {
    fn wake(self: std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

#[derive(Resource)]
struct ProbeDirectory(std::path::PathBuf);

#[derive(Clone)]
struct Probe {
    root: std::path::PathBuf,
    command: Execute,
}

impl vmux_job::Job for Probe {
    type Output = <Execute as vmux_job::Job>::Output;

    fn run(self) -> Self::Output {
        let invocation =
            serde_json::to_vec(&(self.command.program, self.command.arguments)).unwrap();
        std::fs::write(self.root.join("invocation.json"), invocation).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.root.join("hold").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "package probe was not released"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let failed = self.root.join("fail").exists();
        Ok(Some(crate::process::ProcessOutput(std::process::Output {
            status: std::process::ExitStatus::from_raw(if failed { 256 } else { 0 }),
            stdout: Vec::new(),
            stderr: if failed {
                b"package manager refused the operation".to_vec()
            } else {
                Vec::new()
            },
        })))
    }
}

struct ProbePlugin;

impl Plugin for ProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_job::JobPlugin::<Probe>::default())
            .add_systems(
                Update,
                capture
                    .after(ToolTaskSet::Start)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(Update, receive.before(ToolTaskSet::Start));
    }
}

fn capture(
    operations: Query<(Entity, &JobRequest<Execute>)>,
    root: Res<ProbeDirectory>,
    mut commands: Commands,
) {
    for (entity, command) in &operations {
        commands
            .entity(entity)
            .remove::<JobRequest<Execute>>()
            .insert(JobRequest(Probe {
                root: root.0.clone(),
                command: command.0.clone(),
            }));
    }
}

fn receive(mut results: Query<(Entity, &mut JobResult<Probe>)>, mut commands: Commands) {
    for (entity, mut result) in &mut results {
        let result = std::mem::replace(&mut result.0, Err("consumed".into()));
        commands
            .entity(entity)
            .remove::<JobResult<Probe>>()
            .insert(JobResult::<Execute>(result));
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    store: ToolStore,
    source: Entity,
    provider: Entity,
    id: ToolProvider,
}

impl Fixture {
    fn new(provider: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(directory.path(), directory.path());
        let mut manifest = ToolsManifest::default();
        crate::ToolsManifestMut(&mut manifest).set_package(provider, "keep", true);
        crate::ToolsManifestMut(&mut manifest).set_package("unrelated", "other", true);
        crate::ToolsManifestOps(&manifest)
            .write_to(&crate::ToolStoreOps(&store).manifest_path())
            .unwrap();
        std::fs::write(directory.path().join("hold"), "").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            crate::ToolRuntimePlugin,
            ProbePlugin,
        ))
        .insert_resource(ProbeDirectory(directory.path().into()));
        let source = app
            .world_mut()
            .spawn((
                crate::tool_inventory::Registry::default(),
                crate::catalog::Catalog::default(),
                store.clone(),
                manifest,
                crate::tool_inventory::Sequence::default(),
            ))
            .id();
        let id = ToolProvider::new(provider);
        let provider = app
            .world_mut()
            .spawn((
                ToolProviderId(id.clone()),
                crate::observation::PackageProvider,
            ))
            .id();
        Self {
            app,
            directory,
            store,
            source,
            provider,
            id,
        }
    }

    fn notifications(&mut self) -> std::sync::mpsc::Receiver<()> {
        let (wake, events) = std::sync::mpsc::sync_channel(16);
        self.app
            .insert_resource(vmux_ecs::JobWake(std::task::Waker::from(
                std::sync::Arc::new(DrainWake(wake)),
            )));
        events
    }

    fn request<R: Clone + Send + Sync + 'static>(&mut self, request: R) -> Entity
    where
        ToolOperationKey: From<R>,
    {
        self.app
            .world_mut()
            .spawn((
                ToolOperationRequest(request),
                ToolStoreTarget::new(self.source),
                ToolProviderTarget::new(self.provider),
            ))
            .id()
    }

    fn drained(&mut self, requester: Entity) -> bool {
        let world = self.app.world_mut();
        let mut drain = bevy::ecs::system::SystemState::<ToolPackageDrain>::new(world);
        drain.get(world).unwrap().is_drained(requester)
    }

    fn wait_started(&mut self, requester: Entity) -> Entity {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.directory.path().join("invocation.json").exists() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "package process was not accepted"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.app.world().get::<Waiting>(requester).unwrap().work
    }

    fn drain(&mut self, work: Entity) {
        std::fs::remove_file(self.directory.path().join("hold")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.app.world().get_entity(work).is_ok() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "package work did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[test]
fn package_mutations_preserve_other_declarations_and_commit_before_success() {
    for provider in ["npm", "homebrew-formula", "homebrew-cask", "acp", "lsp"] {
        for operation in ["install", "update", "uninstall", "adopt", "forget"] {
            if matches!(provider, "acp" | "lsp") && !matches!(operation, "adopt" | "forget") {
                continue;
            }
            let mut fixture = Fixture::new(provider);
            if matches!(operation, "uninstall" | "forget") {
                let source = format!(
                    "version = 1\n[packages]\n{provider} = ['alpha', 'keep']\nunrelated = ['other']\n"
                );
                std::fs::write(crate::ToolStoreOps(&fixture.store).manifest_path(), source)
                    .unwrap();
                let manifest =
                    ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path())
                        .unwrap();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.source)
                    .insert(manifest);
            }
            let requester = match operation {
                "install" => fixture.request(ToolInstallRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "update" => fixture.request(ToolUpdateRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "uninstall" => fixture.request(ToolUninstallRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "adopt" => fixture.request(ToolAdoptRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                    value: String::new(),
                }),
                "forget" => fixture.request(ToolForgetRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                _ => unreachable!(),
            };
            if matches!(operation, "install" | "update" | "uninstall") {
                let work = fixture.wait_started(requester);
                assert!(
                    fixture
                        .app
                        .world()
                        .get::<ToolOperationSucceeded>(requester)
                        .is_none()
                );
                assert_eq!(
                    crate::ToolsManifestOps(
                        &ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path())
                            .unwrap()
                    )
                    .contains(provider, "alpha"),
                    operation == "uninstall"
                );
                fixture.drain(work);
            } else {
                fixture.app.update();
                let work = fixture.app.world().get::<Waiting>(requester).unwrap().work;
                fixture.drain(work);
                assert!(!fixture.directory.path().join("invocation.json").exists());
            }
            let saved =
                ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
            assert_eq!(
                crate::ToolsManifestOps(&saved).contains(provider, "alpha"),
                !matches!(operation, "uninstall" | "forget"),
                "{provider}/{operation}"
            );
            assert!(crate::ToolsManifestOps(&saved).contains(provider, "keep"));
            assert!(crate::ToolsManifestOps(&saved).contains("unrelated", "other"));
            assert!(
                fixture
                    .app
                    .world()
                    .get::<ToolOperationSucceeded>(requester)
                    .is_some(),
                "{provider}/{operation}"
            );
            assert_eq!(
                fixture.app.world().get::<ToolsManifest>(fixture.source),
                Some(&saved)
            );
            assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
        }
    }
}

#[test]
fn canceled_queued_configuration_never_changes_the_manifest() {
    for adopt in [true, false] {
        let mut fixture = Fixture::new("acp");
        let before = std::fs::read(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let lease = crate::ToolStoreOps(&fixture.store).lease().unwrap();
        let notices = fixture.notifications();
        let requester = if adopt {
            fixture.request(ToolAdoptRequest {
                provider: fixture.id.clone(),
                id: "alpha".into(),
                value: String::new(),
            })
        } else {
            fixture.request(ToolForgetRequest {
                provider: fixture.id.clone(),
                id: "keep".into(),
            })
        };
        fixture.app.update();
        assert!(!fixture.drained(requester));
        while notices.try_recv().is_ok() {}
        fixture
            .app
            .world_mut()
            .entity_mut(requester)
            .insert(OperationState::Canceled);
        fixture.app.update();
        assert!(fixture.drained(requester));
        assert!(
            notices.try_recv().is_ok(),
            "queued package retirement must wake its parent before another input"
        );
        drop(lease);
        for _ in 0..3 {
            fixture.app.update();
        }
        assert!(fixture.drained(requester));
        assert_eq!(
            std::fs::read(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before
        );
        assert!(!fixture.directory.path().join("invocation.json").exists());
        assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn canceled_and_replaced_package_work_retains_its_lease_until_native_drain() {
    for interruption in [
        "cancel",
        "provider",
        "provider-target",
        "store-target",
        "store",
        "requester",
        "input",
        "waiting",
    ] {
        let mut fixture = Fixture::new("npm");
        let requester = fixture.request(ToolInstallRequest {
            provider: fixture.id.clone(),
            id: "alpha".into(),
        });
        let work = fixture.wait_started(requester);
        assert!(!fixture.drained(requester));
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(requester)
                    .insert(OperationState::Canceled);
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "provider-target" => {
                let other = fixture
                    .app
                    .world_mut()
                    .spawn((
                        ToolProviderId(fixture.id.clone()),
                        crate::observation::PackageProvider,
                    ))
                    .id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(requester)
                    .insert(ToolProviderTarget::new(other));
            }
            "store-target" => {
                let other = fixture.app.world_mut().spawn(fixture.store.clone()).id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(requester)
                    .insert(ToolStoreTarget::new(other));
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.source)
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            "requester" => {
                fixture.app.world_mut().despawn(requester);
            }
            "input" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(requester)
                    .insert(ToolOperationRequest(ToolInstallRequest {
                        provider: fixture.id.clone(),
                        id: "beta".into(),
                    }));
            }
            "waiting" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(requester)
                    .insert(Waiting {
                        work: Entity::PLACEHOLDER,
                    });
            }
            _ => unreachable!(),
        }
        for _ in 0..4 {
            fixture.app.update();
        }
        assert!(
            fixture.app.world().get_entity(work).is_ok(),
            "{interruption}"
        );
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_none(),
            "{interruption}: lease released before native IO drain"
        );
        assert!(!fixture.drained(requester), "{interruption}");
        fixture.drain(work);
        assert!(fixture.drained(requester), "{interruption}");
        assert!(
            !crate::ToolsManifestOps(
                &ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap()
            )
            .contains("npm", "alpha")
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(requester)
                .is_none(),
            "{interruption}"
        );
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
        if interruption == "waiting" {
            assert_eq!(
                fixture.app.world().get::<Waiting>(requester).unwrap().work,
                Entity::PLACEHOLDER
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<OperationRetained>(requester)
                    .is_some()
            );
        } else if fixture.app.world().get_entity(requester).is_ok() {
            assert!(fixture.app.world().get::<Waiting>(requester).is_none());
            assert!(
                fixture
                    .app
                    .world()
                    .get::<OperationRetained>(requester)
                    .is_none()
            );
        }
    }
}

#[test]
fn package_process_and_save_failures_preserve_committed_declarations() {
    for failure in ["process", "save"] {
        let mut fixture = Fixture::new("npm");
        let requester = fixture.request(ToolInstallRequest {
            provider: fixture.id.clone(),
            id: "alpha".into(),
        });
        let work = fixture.wait_started(requester);
        if failure == "process" {
            std::fs::write(fixture.directory.path().join("fail"), "").unwrap();
        } else {
            std::fs::remove_file(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
            std::fs::create_dir(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        }
        fixture.drain(work);
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationFailed>(requester)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(requester)
                .is_none()
        );
        assert!(
            !crate::ToolsManifestOps(
                fixture
                    .app
                    .world()
                    .get::<ToolsManifest>(fixture.source)
                    .unwrap()
            )
            .contains("npm", "alpha")
        );
        assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn protected_casks_and_option_like_package_names_never_start_native_mutation() {
    for (provider, name) in [("homebrew-cask", "vmux"), ("npm", "--prefix=/outside")] {
        let mut fixture = Fixture::new(provider);
        let requester = fixture.request(ToolUninstallRequest {
            provider: fixture.id.clone(),
            id: name.into(),
        });
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationFailed>(requester)
                .is_some()
        );
        assert!(!fixture.directory.path().join("invocation.json").exists());
        assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
    }
}
