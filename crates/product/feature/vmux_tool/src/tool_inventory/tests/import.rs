use std::os::unix::process::ExitStatusExt;

use bevy::prelude::{App, Commands, Entity, Plugin, Query, Res, Resource, Update};
use vmux_ecs::{EntityTarget, OperationRetained, OperationState};

use super::super::*;
use crate::catalog::Catalog;
use crate::state::ToolProvider;
use crate::storage::WriteRequest;

#[derive(Resource, Clone)]
struct ImportProcess {
    root: std::path::PathBuf,
}

impl vmux_job::Job for ImportProcess {
    type Output = Result<Option<crate::process::ProcessOutput>, String>;

    fn run(self) -> Self::Output {
        std::fs::write(self.root.join("started"), "").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.root.join("hold").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "import fixture was not released"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if self.root.join("fail").exists() {
            return Err("fixture provider refused the scan".into());
        }
        let stdout = std::fs::read(self.root.join("output.json")).unwrap();
        Ok(Some(crate::process::ProcessOutput(std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout,
            stderr: Vec::new(),
        })))
    }
}

struct ImportProcessPlugin;

impl Plugin for ImportProcessPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_job::JobPlugin::<ImportProcess>::default())
            .add_systems(
                Update,
                intercept_process
                    .after(ToolTaskSet::Start)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(Update, receive_process.before(ToolTaskSet::Start));
    }
}

fn intercept_process(
    requests: Query<(Entity, &vmux_job::JobRequest<crate::io::Execute>)>,
    process: Res<ImportProcess>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        assert_eq!(request.0.program, "npm");
        commands
            .entity(entity)
            .remove::<vmux_job::JobRequest<crate::io::Execute>>()
            .insert(vmux_job::JobRequest(process.clone()));
    }
}

fn receive_process(
    mut results: Query<(Entity, &mut vmux_job::JobResult<ImportProcess>)>,
    process: Res<ImportProcess>,
    mut commands: Commands,
) {
    for (entity, mut result) in &mut results {
        let result = std::mem::replace(&mut result.0, Err("consumed".into()));
        let mut entity = commands.entity(entity);
        entity
            .remove::<vmux_job::JobResult<ImportProcess>>()
            .insert(vmux_job::JobResult::<crate::io::Execute>(result));
        if process.root.join("diagnostic").exists() {
            entity.insert(crate::observation::Diagnostics(vec![
                "fixture observation was incomplete".into(),
            ]));
        }
    }
}

struct ImportFixture {
    app: App,
    directory: tempfile::TempDir,
    store: ToolStore,
    registry: Entity,
    provider: Entity,
    requester: Entity,
}

impl ImportFixture {
    fn new(source: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(directory.path(), directory.path());
        std::fs::create_dir_all(crate::ToolStoreOps(&store).root()).unwrap();
        std::fs::write(crate::ToolStoreOps(&store).manifest_path(), source).unwrap();
        std::fs::write(directory.path().join("hold"), "").unwrap();
        std::fs::write(
            directory.path().join("output.json"),
            br#"{"dependencies":{"alpha":{"version":"1"},"beta":{"version":"2"}}}"#,
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            crate::ToolRuntimePlugin,
            crate::npm::NpmToolPlugin,
            ImportProcessPlugin,
        ))
        .insert_resource(ImportProcess {
            root: directory.path().into(),
        });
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
        let provider = app
            .world_mut()
            .spawn((
                crate::npm::NpmProvider,
                ToolProviderId(ToolProvider::new("npm")),
                crate::observation::Handler,
                crate::observation::PackageProvider,
            ))
            .id();
        let requester = app
            .world_mut()
            .spawn((
                crate::ToolOperationRequest(crate::state::ToolImportRequest {
                    provider: ToolProvider::new("npm"),
                    value: String::new(),
                }),
                EntityTarget::<ToolStore>::new(registry),
                EntityTarget::<ToolProviderId>::new(provider),
            ))
            .id();
        Self {
            app,
            directory,
            store,
            registry,
            provider,
            requester,
        }
    }

    fn wait_started(&mut self) -> Entity {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.directory.path().join("started").exists() {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "import provider did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.app
            .world()
            .get::<ImportWaiting>(self.requester)
            .unwrap()
            .scan
    }

    fn drain(&mut self, scan: Entity) {
        std::fs::remove_file(self.directory.path().join("hold")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.app.world().get_entity(scan).is_ok() {
            self.app.update();
            assert!(std::time::Instant::now() < deadline, "import did not drain");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[test]
fn installed_import_saves_observed_packages_and_preserves_other_declarations() {
    let mut fixture = ImportFixture::new(
        "(version: 1, packages: {\"npm\": [\"declared\"], \"fixture\": [\"unrelated\"]})\n",
    );
    let scan = fixture.wait_started();
    fixture.drain(scan);
    let saved = ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    assert_eq!(saved.packages["npm"], ["alpha", "beta", "declared"]);
    assert_eq!(saved.packages["fixture"], ["unrelated"]);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::ToolOperationSucceeded>(fixture.requester)
            .unwrap()
            .0,
        "imported 2 npm item(s)"
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(fixture.requester),
        Some(&OperationState::Succeeded)
    );
    assert_eq!(
        fixture.app.world().get::<ToolsManifest>(fixture.registry),
        Some(&saved)
    );
    assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn installed_import_rejects_late_results_after_owner_replacement_or_cancellation() {
    let source = "(version: 1)\n";
    for interruption in [
        "cancel",
        "provider",
        "provider-target",
        "store-target",
        "store",
        "requester",
        "replacement",
    ] {
        let mut fixture = ImportFixture::new(source);
        let scan = fixture.wait_started();
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(OperationState::Canceled);
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "provider-target" => {
                let replacement = fixture
                    .app
                    .world_mut()
                    .spawn((
                        ToolProviderId(ToolProvider::new("npm")),
                        crate::observation::Handler,
                        crate::observation::PackageProvider,
                    ))
                    .id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(EntityTarget::<ToolProviderId>::new(replacement));
            }
            "store-target" => {
                let replacement = fixture.app.world_mut().spawn(fixture.store.clone()).id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(EntityTarget::<ToolStore>::new(replacement));
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            "requester" => {
                fixture.app.world_mut().despawn(fixture.requester);
            }
            "replacement" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(ImportWaiting {
                        scan: Entity::PLACEHOLDER,
                    });
            }
            _ => unreachable!(),
        }
        for _ in 0..4 {
            fixture.app.update();
        }
        assert!(
            fixture.app.world().get_entity(scan).is_ok(),
            "{interruption}: native scan must remain owned"
        );
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_none(),
            "{interruption}: lease released before IO drain"
        );
        fixture.drain(scan);
        assert_eq!(
            std::fs::read_to_string(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            source,
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::ToolOperationSucceeded>(fixture.requester)
                .is_none(),
            "{interruption}"
        );
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
        if interruption == "replacement" {
            assert_eq!(
                fixture
                    .app
                    .world()
                    .get::<ImportWaiting>(fixture.requester)
                    .unwrap()
                    .scan,
                Entity::PLACEHOLDER
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<OperationRetained>(fixture.requester)
                    .is_some()
            );
        } else if fixture.app.world().get_entity(fixture.requester).is_ok() {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<OperationRetained>(fixture.requester)
                    .is_none(),
                "{interruption}"
            );
            assert!(
                fixture
                    .app
                    .world()
                    .get::<ImportWaiting>(fixture.requester)
                    .is_none(),
                "{interruption}"
            );
        }
    }
}

#[test]
fn queued_import_writes_refuse_replaced_owners_and_preserve_committed_configuration() {
    for interruption in ["cancel", "requester", "provider", "store"] {
        let mut fixture = ImportFixture::new("(version: 1)\n");
        let scan = fixture.wait_started();
        std::fs::remove_file(fixture.directory.path().join("hold")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while fixture.app.world().get::<WriteRequest>(scan).is_none() {
            fixture.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "import did not accept persistence"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(crate::ToolStoreOps(&fixture.store).lease().is_none());
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(OperationState::Canceled);
            }
            "requester" => {
                fixture.app.world_mut().despawn(fixture.requester);
            }
            "provider" => {
                fixture.app.world_mut().despawn(fixture.provider);
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    ));
            }
            _ => unreachable!(),
        }
        while fixture.app.world().get_entity(scan).is_ok() {
            fixture.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "accepted import write did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let saved =
            ToolsManifest::read(&crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        assert!(
            !crate::ToolsManifestOps(&saved).contains("npm", "alpha"),
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::ToolOperationSucceeded>(fixture.requester)
                .is_none(),
            "{interruption}"
        );
        assert!(
            !crate::ToolsManifestOps(
                fixture
                    .app
                    .world()
                    .get::<ToolsManifest>(fixture.registry)
                    .unwrap()
            )
            .contains("npm", "alpha"),
            "{interruption}"
        );
        if interruption != "store" {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<Registry>(fixture.registry)
                    .unwrap()
                    .dirty,
                "{interruption}"
            );
        }
        assert!(
            crate::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
    }
}

#[test]
fn installed_import_reports_provider_errors_and_diagnostics_without_partial_saves() {
    let source = "(version: 1)\n";
    for failure in ["fail", "diagnostic"] {
        let mut fixture = ImportFixture::new(source);
        let scan = fixture.wait_started();
        std::fs::write(fixture.directory.path().join(failure), "").unwrap();
        fixture.drain(scan);
        assert_eq!(
            std::fs::read_to_string(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            source
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::ToolOperationFailed>(fixture.requester)
                .unwrap()
                .0
                .contains("fixture")
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::ToolOperationSucceeded>(fixture.requester)
                .is_none()
        );
        assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn installed_import_reports_failed_persistence_and_preserves_committed_state() {
    let mut fixture = ImportFixture::new("(version: 1)\n");
    let scan = fixture.wait_started();
    std::fs::remove_file(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    std::fs::create_dir(crate::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    fixture.drain(scan);
    assert!(
        fixture
            .app
            .world()
            .get::<crate::ToolOperationFailed>(fixture.requester)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<crate::ToolOperationSucceeded>(fixture.requester)
            .is_none()
    );
    assert!(
        !crate::ToolsManifestOps(
            fixture
                .app
                .world()
                .get::<ToolsManifest>(fixture.registry)
                .unwrap()
        )
        .contains("npm", "alpha")
    );
    assert!(crate::ToolStoreOps(&fixture.store).lease().is_some());
}
