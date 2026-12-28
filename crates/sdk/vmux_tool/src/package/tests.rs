use std::os::unix::process::ExitStatusExt;

use bevy_app::prelude::{App, Update};
use bevy_ecs::prelude::{Commands, Entity, Query, Res, Resource};
use vmux_ecs::OperationBundle;
use vmux_job::{BlockingRuntime, BlockingTaskSpawned, JobWake, Lane};

use super::*;
use crate::OperationSucceeded;
use crate::io::{Execute, ExecuteOutcome};

struct ForgetFixture {
    app: App,
    directory: tempfile::TempDir,
    store: Store,
    source: Entity,
    provider: Entity,
}

impl ForgetFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path(), directory.path());
        let mut manifest = ToolsManifest::default();
        manifest = std::mem::take(&mut manifest).with_package("npm", "keep", true);
        manifest = std::mem::take(&mut manifest).with_package("npm", "remove", true);
        store.paths.write_manifest(&manifest).unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_feature::RegistryPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::manifest::FeaturePlugin::new(crate::Feature::MANIFEST),
            crate::ToolRuntimePlugin,
            crate::npm::NpmToolPlugin,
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
            .query::<(Entity, &ProviderId)>()
            .iter(app.world())
            .find(|(_, id)| id.0.is("npm"))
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
                OperationBundle::try_new("test.npm.forget").unwrap(),
                ToolStoreTarget::new(self.source),
                ToolProviderTarget::new(self.provider),
                OperationSpec(ForgetRequest {
                    provider: Provider::new("npm"),
                    id: "remove".into(),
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
                .query::<&PackageRequester>()
                .iter(self.app.world())
                .any(|active| active.0 == requester);
            let finished = self.app.world().get_entity(requester).is_err()
                || self
                    .app
                    .world()
                    .get::<OperationFinished>(requester)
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
                "package configuration did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn package_forget_commits_configuration_through_the_registered_store_systems() {
    let mut fixture = ForgetFixture::new();
    let request = fixture.forget();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationSucceeded>(request)
            .is_some()
    );
    let manifest = ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
    assert_eq!(manifest.packages["npm"], ["keep"]);
    assert!(fixture.store.execution.lease().is_some());
}

#[test]
fn package_forget_refuses_cancelled_replaced_and_orphaned_configuration_owners() {
    for interruption in ["cancel", "store", "provider", "requester"] {
        let mut fixture = ForgetFixture::new();
        let before = std::fs::read(fixture.store.paths.manifest_path()).unwrap();
        let blocker = fixture.store.execution.lease().unwrap();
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
                    .insert(Store::new(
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
            std::fs::read(fixture.store.paths.manifest_path()).unwrap(),
            before,
            "{interruption}"
        );
        assert!(fixture.store.execution.lease().is_some(), "{interruption}");
        assert!(
            fixture
                .app
                .world()
                .get::<OperationSucceeded>(request)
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

fn capture(
    operations: Query<(Entity, &Execute)>,
    root: Res<ProbeDirectory>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, command) in &operations {
        let root = root.0.clone();
        let command = command.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let invocation = serde_json::to_vec(&(command.program, command.arguments)).unwrap();
                std::fs::write(root.join("invocation.json"), invocation).unwrap();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while root.join("hold").exists() {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "package probe was not released"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                let failed = root.join("fail").exists();
                ExecuteOutcome(Ok(Some(crate::process::ProcessOutput(
                    std::process::Output {
                        status: std::process::ExitStatus::from_raw(if failed { 256 } else { 0 }),
                        stdout: Vec::new(),
                        stderr: if failed {
                            b"package manager refused the operation".to_vec()
                        } else {
                            Vec::new()
                        },
                    },
                ))))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .remove::<Execute>()
                .insert(OperationState::Running);
        }
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    store: Store,
    source: Entity,
    provider: Entity,
    id: Provider,
}

impl Fixture {
    fn new(provider: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path(), directory.path());
        let mut manifest = ToolsManifest::default();
        manifest = std::mem::take(&mut manifest).with_package(provider, "keep", true);
        manifest = std::mem::take(&mut manifest).with_package("unrelated", "other", true);
        store.paths.write_manifest(&manifest).unwrap();
        std::fs::write(directory.path().join("hold"), "").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            crate::ToolRuntimePlugin,
        ))
        .add_systems(
            Update,
            capture
                .after(ToolTaskSet::Start)
                .before(vmux_job::JobSet::Submit),
        )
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
        let id = Provider::new(provider);
        let provider = app
            .world_mut()
            .spawn((ProviderId(id.clone()), crate::observation::PackageProvider))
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
        OperationKey: From<R>,
    {
        self.app
            .world_mut()
            .spawn((
                OperationSpec(request),
                ToolStoreTarget::new(self.source),
                ToolProviderTarget::new(self.provider),
            ))
            .id()
    }

    fn drained(&mut self, requester: Entity) -> bool {
        let world = self.app.world_mut();
        !world
            .query::<&PackageRequester>()
            .iter(world)
            .any(|active| active.0 == requester)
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
                    "(version: 1, packages: {{\"{provider}\": [\"alpha\", \"keep\"], \"unrelated\": [\"other\"]}})\n"
                );
                std::fs::write(fixture.store.paths.manifest_path(), source).unwrap();
                let manifest = ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.source)
                    .insert(manifest);
            }
            let requester = match operation {
                "install" => fixture.request(InstallRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "update" => fixture.request(UpdateRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "uninstall" => fixture.request(UninstallRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                }),
                "adopt" => fixture.request(AdoptRequest {
                    provider: fixture.id.clone(),
                    id: "alpha".into(),
                    value: String::new(),
                }),
                "forget" => fixture.request(ForgetRequest {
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
                        .get::<OperationSucceeded>(requester)
                        .is_none()
                );
                assert_eq!(
                    ToolsManifest::read(&fixture.store.paths.manifest_path())
                        .unwrap()
                        .packages
                        .get(provider)
                        .is_some_and(|packages| packages.iter().any(|package| package == "alpha")),
                    operation == "uninstall"
                );
                fixture.drain(work);
            } else {
                fixture.app.update();
                let work = fixture.app.world().get::<Waiting>(requester).unwrap().work;
                fixture.drain(work);
                assert!(!fixture.directory.path().join("invocation.json").exists());
            }
            let saved = ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
            assert_eq!(
                saved
                    .packages
                    .get(provider)
                    .is_some_and(|packages| packages.iter().any(|package| package == "alpha")),
                !matches!(operation, "uninstall" | "forget"),
                "{provider}/{operation}"
            );
            assert!(
                saved
                    .packages
                    .get(provider)
                    .is_some_and(|packages| packages.iter().any(|package| package == "keep"))
            );
            assert!(
                saved
                    .packages
                    .get("unrelated")
                    .is_some_and(|packages| packages.iter().any(|package| package == "other"))
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<OperationSucceeded>(requester)
                    .is_some(),
                "{provider}/{operation}"
            );
            assert_eq!(
                fixture.app.world().get::<ToolsManifest>(fixture.source),
                Some(&saved)
            );
            assert!(fixture.store.execution.lease().is_some());
        }
    }
}

#[test]
fn canceled_queued_configuration_never_changes_the_manifest() {
    for adopt in [true, false] {
        let mut fixture = Fixture::new("acp");
        let before = std::fs::read(fixture.store.paths.manifest_path()).unwrap();
        let lease = fixture.store.execution.lease().unwrap();
        let notices = fixture.notifications();
        let requester = if adopt {
            fixture.request(AdoptRequest {
                provider: fixture.id.clone(),
                id: "alpha".into(),
                value: String::new(),
            })
        } else {
            fixture.request(ForgetRequest {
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
            std::fs::read(fixture.store.paths.manifest_path()).unwrap(),
            before
        );
        assert!(!fixture.directory.path().join("invocation.json").exists());
        assert!(fixture.store.execution.lease().is_some());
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
        let requester = fixture.request(InstallRequest {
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
                        ProviderId(fixture.id.clone()),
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
                    .insert(Store::new(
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
                    .insert(OperationSpec(InstallRequest {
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
            fixture.store.execution.lease().is_none(),
            "{interruption}: lease released before native IO drain"
        );
        assert!(!fixture.drained(requester), "{interruption}");
        fixture.drain(work);
        assert!(fixture.drained(requester), "{interruption}");
        assert!(
            !ToolsManifest::read(&fixture.store.paths.manifest_path())
                .unwrap()
                .packages
                .get("npm")
                .is_some_and(|packages| packages.iter().any(|package| package == "alpha"))
        );
        assert!(
            fixture
                .app
                .world()
                .get::<OperationSucceeded>(requester)
                .is_none(),
            "{interruption}"
        );
        assert!(fixture.store.execution.lease().is_some(), "{interruption}");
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
        let requester = fixture.request(InstallRequest {
            provider: fixture.id.clone(),
            id: "alpha".into(),
        });
        let work = fixture.wait_started(requester);
        if failure == "process" {
            std::fs::write(fixture.directory.path().join("fail"), "").unwrap();
        } else {
            std::fs::remove_file(fixture.store.paths.manifest_path()).unwrap();
            std::fs::create_dir(fixture.store.paths.manifest_path()).unwrap();
        }
        fixture.drain(work);
        assert!(
            fixture
                .app
                .world()
                .get::<OperationFailed>(requester)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<OperationSucceeded>(requester)
                .is_none()
        );
        assert!(
            !fixture
                .app
                .world()
                .get::<ToolsManifest>(fixture.source)
                .unwrap()
                .packages
                .get("npm")
                .is_some_and(|packages| packages.iter().any(|package| package == "alpha"))
        );
        assert!(fixture.store.execution.lease().is_some());
    }
}

#[test]
fn protected_casks_and_option_like_package_names_never_start_native_mutation() {
    for (provider, name) in [("homebrew-cask", "vmux"), ("npm", "--prefix=/outside")] {
        let mut fixture = Fixture::new(provider);
        let requester = fixture.request(UninstallRequest {
            provider: fixture.id.clone(),
            id: name.into(),
        });
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<OperationFailed>(requester)
                .is_some()
        );
        assert!(!fixture.directory.path().join("invocation.json").exists());
        assert!(fixture.store.execution.lease().is_some());
    }
}
