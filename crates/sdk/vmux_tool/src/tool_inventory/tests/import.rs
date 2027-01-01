use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Output};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, Query, Res, Resource, With};
use vmux_ecs::{EntityTarget, JobWake, OperationRetained, OperationState};
use vmux_job::{WorkerRuntime, WorkerTaskSpawned};

use super::super::*;
use crate::catalog::Catalog;
use crate::state::Provider;
use crate::storage::WriteSpec;

#[derive(Resource, Clone)]
struct ImportProcess {
    root: PathBuf,
}

#[derive(bevy_ecs::prelude::Component)]
struct ImportProbe;

struct ImportProcessPlugin;

impl Plugin for ImportProcessPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            intercept_process
                .after(ToolTaskSet::Start)
                .before(vmux_job::JobSet::Submit),
        )
        .add_systems(Update, attach_diagnostic.before(ToolTaskSet::Start));
    }
}

fn intercept_process(
    requests: Query<(Entity, &crate::io::Execute)>,
    process: Res<ImportProcess>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        assert_eq!(request.program, "npm");
        let root = process.root.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            vmux_job::Lane::Short,
            move |_| {
                fs::write(root.join("started"), "").unwrap();
                let deadline = Instant::now() + Duration::from_secs(5);
                while root.join("hold").exists() {
                    assert!(Instant::now() < deadline, "import fixture was not released");
                    thread::sleep(Duration::from_millis(2));
                }
                if root.join("fail").exists() {
                    return crate::io::ExecuteOutcome(Err(
                        "fixture provider refused the scan".into()
                    ));
                }
                let stdout = fs::read(root.join("output.json")).unwrap();
                crate::io::ExecuteOutcome(Ok(Some(crate::process::ProcessOutput(Output {
                    status: ExitStatus::from_raw(0),
                    stdout,
                    stderr: Vec::new(),
                }))))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .remove::<crate::io::Execute>()
                .insert((ImportProbe, OperationState::Running));
        }
    }
}

fn attach_diagnostic(
    results: Query<Entity, (With<ImportProbe>, With<crate::io::ExecuteOutcome>)>,
    process: Res<ImportProcess>,
    mut commands: Commands,
) {
    for entity in &results {
        let mut entity = commands.entity(entity);
        entity.remove::<ImportProbe>();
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
    store: Store,
    registry: Entity,
    provider: Entity,
    requester: Entity,
}

impl ImportFixture {
    fn new(source: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((directory.path(), directory.path()));
        fs::create_dir_all(store.paths.config_dir.join("tools")).unwrap();
        fs::write(store.paths.config_dir.join("tools.ron"), source).unwrap();
        fs::write(directory.path().join("hold"), "").unwrap();
        fs::write(
            directory.path().join("output.json"),
            br#"{"dependencies":{"alpha":{"version":"1"},"beta":{"version":"2"}}}"#,
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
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
                ProviderId(Provider::new("npm")),
                crate::observation::Handler,
                crate::observation::PackageProvider,
            ))
            .id();
        let requester = app
            .world_mut()
            .spawn((
                crate::OperationSpec(crate::state::ImportRequest {
                    provider: Provider::new("npm"),
                    value: String::new(),
                }),
                EntityTarget::<Store>::new(registry),
                EntityTarget::<ProviderId>::new(provider),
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
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.directory.path().join("started").exists() {
            self.app.update();
            assert!(Instant::now() < deadline, "import provider did not start");
            thread::sleep(Duration::from_millis(2));
        }
        self.app
            .world()
            .get::<ImportWaiting>(self.requester)
            .unwrap()
            .scan
    }

    fn drain(&mut self, scan: Entity) {
        fs::remove_file(self.directory.path().join("hold")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.app.world().get_entity(scan).is_ok() {
            self.app.update();
            assert!(Instant::now() < deadline, "import did not drain");
            thread::sleep(Duration::from_millis(2));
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
    let saved = ToolsManifest::try_from(fixture.store.paths.config_dir.join("tools.ron").as_path())
        .unwrap();
    assert_eq!(saved.packages["npm"], ["alpha", "beta", "declared"]);
    assert_eq!(saved.packages["fixture"], ["unrelated"]);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::OperationSucceeded>(fixture.requester)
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
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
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
                        ProviderId(Provider::new("npm")),
                        crate::observation::Handler,
                        crate::observation::PackageProvider,
                    ))
                    .id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(EntityTarget::<ProviderId>::new(replacement));
            }
            "store-target" => {
                let replacement = fixture.app.world_mut().spawn(fixture.store.clone()).id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.requester)
                    .insert(EntityTarget::<Store>::new(replacement));
            }
            "store" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.registry)
                    .insert(Store::from((
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    )));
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
            crate::Lease::try_from(&fixture.store.execution).is_err(),
            "{interruption}: lease released before IO drain"
        );
        fixture.drain(scan);
        assert_eq!(
            fs::read_to_string(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            source,
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::OperationSucceeded>(fixture.requester)
                .is_none(),
            "{interruption}"
        );
        assert!(
            crate::Lease::try_from(&fixture.store.execution).is_ok(),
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
        fs::remove_file(fixture.directory.path().join("hold")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture.app.world().get::<WriteSpec>(scan).is_none() {
            fixture.app.update();
            assert!(
                Instant::now() < deadline,
                "import did not accept persistence"
            );
            thread::sleep(Duration::from_millis(2));
        }
        assert!(crate::Lease::try_from(&fixture.store.execution).is_err());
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
                    .insert(Store::from((
                        fixture.directory.path().join("replacement"),
                        fixture.directory.path(),
                    )));
            }
            _ => unreachable!(),
        }
        while fixture.app.world().get_entity(scan).is_ok() {
            fixture.app.update();
            assert!(
                Instant::now() < deadline,
                "accepted import write did not drain"
            );
            thread::sleep(Duration::from_millis(2));
        }
        let saved =
            ToolsManifest::try_from(fixture.store.paths.config_dir.join("tools.ron").as_path())
                .unwrap();
        assert!(
            !saved
                .packages
                .get("npm")
                .is_some_and(|packages| packages.iter().any(|package| package == "alpha")),
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::OperationSucceeded>(fixture.requester)
                .is_none(),
            "{interruption}"
        );
        assert!(
            !fixture
                .app
                .world()
                .get::<ToolsManifest>(fixture.registry)
                .unwrap()
                .packages
                .get("npm")
                .is_some_and(|packages| packages.iter().any(|package| package == "alpha")),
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
            crate::Lease::try_from(&fixture.store.execution).is_ok(),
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
        fs::write(fixture.directory.path().join(failure), "").unwrap();
        fixture.drain(scan);
        assert_eq!(
            fs::read_to_string(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            source
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::OperationFailed>(fixture.requester)
                .unwrap()
                .0
                .contains("fixture")
        );
        assert!(
            fixture
                .app
                .world()
                .get::<crate::OperationSucceeded>(fixture.requester)
                .is_none()
        );
        assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
    }
}

#[test]
fn installed_import_reports_failed_persistence_and_preserves_committed_state() {
    let mut fixture = ImportFixture::new("(version: 1)\n");
    let scan = fixture.wait_started();
    fs::remove_file(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    fs::create_dir(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    fixture.drain(scan);
    assert!(
        fixture
            .app
            .world()
            .get::<crate::OperationFailed>(fixture.requester)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<crate::OperationSucceeded>(fixture.requester)
            .is_none()
    );
    assert!(
        !fixture
            .app
            .world()
            .get::<ToolsManifest>(fixture.registry)
            .unwrap()
            .packages
            .get("npm")
            .is_some_and(|packages| packages.iter().any(|package| package == "alpha"))
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
}
