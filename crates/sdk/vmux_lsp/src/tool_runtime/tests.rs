use super::super::install_runtime as package;
use super::super::store::Receipt;
use super::*;
use crate::package_path::PackageName;
use crate::store::{ManagedBinPath, PackageDir, PackageLayout, PackageStore, ReceiptWritten};
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Add, Commands, Entity, Name, On, Query, Res, ResMut, Resource, With};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};
use vmux_ecs::OperationState;
use vmux_ecs::{OperationBundle, OperationRetained};
use vmux_profile::{ActiveProfile, Profile, ProfileDirectories, ProfilePaths};
use vmux_tool::io::Execute;
use vmux_tool::state::ToolProvider;
use vmux_tool::state::{
    ToolAdoptRequest, ToolForgetRequest, ToolInstallRequest, ToolUninstallRequest,
    ToolUpdateRequest,
};
use vmux_tool::{ToolOperationSpec, ToolOperationSucceeded};

#[derive(Resource)]
struct NpmEndpoint(PathBuf);

struct NativeFixturePlugin;

#[derive(Resource, Default)]
struct Delivery(Vec<(Entity, Entity)>);

impl Plugin for NativeFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(npm_endpoint)
            .add_observer(defer_adopt)
            .add_observer(defer_forget)
            .add_observer(invalidate_after_backup);
    }
}

fn defer_adopt(
    trigger: On<Add<ToolOperationSpec<ToolAdoptRequest>>>,
    requests: Query<&ToolStoreTarget, With<ConfigurationFor>>,
    mut delivery: ResMut<Delivery>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if let Ok(target) = requests.get(entity) {
        delivery
            .0
            .push((entity, vmux_ecs::EntityTargetOps(*target).entity()));
        commands.entity(entity).remove::<ToolStoreTarget>();
    }
}

fn defer_forget(
    trigger: On<Add<ToolOperationSpec<ToolForgetRequest>>>,
    requests: Query<&ToolStoreTarget, With<ConfigurationFor>>,
    mut delivery: ResMut<Delivery>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if let Ok(target) = requests.get(entity) {
        delivery
            .0
            .push((entity, vmux_ecs::EntityTargetOps(*target).entity()));
        commands.entity(entity).remove::<ToolStoreTarget>();
    }
}

fn npm_endpoint(
    trigger: On<Add<Execute>>,
    requests: Query<&Execute>,
    endpoint: Res<NpmEndpoint>,
    mut commands: Commands,
) {
    let Ok(request) = requests.get(trigger.event_target()) else {
        return;
    };
    if request.program != "npm" {
        return;
    }
    let mut request = request.clone();
    request.program = endpoint.0.to_string_lossy().into_owned();
    commands.entity(trigger.event_target()).insert(request);
}

struct Fixture {
    app: App,
    directory: vmux_test::TestTempDir,
    store: ToolStore,
    source: Entity,
    provider: Entity,
    profile: Entity,
    catalog: Entity,
    packages: PackageStore,
}

impl Fixture {
    fn new() -> Self {
        let directory = vmux_test::TestTempDir::new("vmux-ed-lsp-tool").unwrap();
        let program = directory
            .write_file(
                "fixture-npm",
                r##"#!/usr/bin/env python3
import pathlib, sys
root = pathlib.Path(sys.argv[sys.argv.index("--prefix") + 1])
binary = root / "node_modules/.bin/server"
binary.parent.mkdir(parents=True)
binary.write_text("#!/bin/sh\nprintf language-ready")
"##,
            )
            .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut app = App::new();
        app.insert_resource(NpmEndpoint(program))
            .init_resource::<Delivery>()
            .add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_job::JobsPlugin,
                vmux_tool::ToolRuntimePlugin,
                package::InstallPlugin,
                LspToolPlugin,
                NativeFixturePlugin,
            ));
        let paths = ProfilePaths::at(Profile::named("test"), directory.path().join("data"));
        let packages = PackageStore::from(paths.lsp());
        let profile = app
            .world_mut()
            .spawn((
                Name::new("Test"),
                ActiveProfile(Profile::named("test")),
                ProfileDirectories(paths),
            ))
            .id();
        let mut catalog = Catalog::new();
        catalog.ready = true;
        catalog.revision = 1;
        let catalog = app
            .world_mut()
            .spawn((
                catalog,
                CatalogSource::new(
                    PackageLayout::from(&packages).catalog_path,
                    Some(profile),
                    None,
                ),
            ))
            .id();
        app.world_mut().spawn((
            Package {
                name: PackageName::try_from("server").unwrap(),
                description: String::new(),
                languages: Vec::new(),
                categories: Vec::new(),
                source_id: "pkg:npm/server@1.2.3".into(),
                assets: Vec::new(),
                bin: Default::default(),
            },
            ChildOf(catalog),
        ));
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        let mut manifest = vmux_tool::ToolsManifest::default();
        manifest = std::mem::take(&mut manifest).with_package("other", "preserved", true);
        store.paths.write_manifest(&manifest).unwrap();
        let source = app.world_mut().spawn(store.clone()).id();
        let provider = app
            .world_mut()
            .spawn((
                ToolProviderId(ToolProvider::new("lsp")),
                vmux_tool::observation::PackageProvider,
            ))
            .id();
        Self {
            app,
            directory,
            store,
            source,
            provider,
            profile,
            catalog,
            packages,
        }
    }

    fn request<R: Send + Sync + 'static>(&mut self, request: R) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("lsp.tool.fixture").unwrap(),
                ToolOperationSpec(request),
                ToolStoreTarget::new(self.source),
                ToolProviderTarget::new(self.provider),
            ))
            .id()
    }

    fn configured(&mut self, operation: Entity) -> Entity {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.app.world().get::<Configuration>(operation).is_none() {
            self.app.update();
            assert!(
                Instant::now() < deadline,
                "LSP native preparation did not reach configuration"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        self.app.world().get::<Configuration>(operation).unwrap().0
    }

    fn finish(&mut self, operation: Entity) {
        let pending = std::mem::take(&mut self.app.world_mut().resource_mut::<Delivery>().0);
        for (entity, store) in pending {
            if let Ok(mut request) = self.app.world_mut().get_entity_mut(entity) {
                request.insert(ToolStoreTarget::new(store));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let world = self.app.world_mut();
            if world.get::<Selection>(operation).is_none()
                && world
                    .query::<&ConfigurationFor>()
                    .iter(world)
                    .next()
                    .is_none()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "LSP tool configuration did not drain"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn install_and_update_succeed_only_after_the_managed_manifest_commits() {
    for update in [false, true] {
        let mut fixture = Fixture::new();
        let before = std::fs::read(fixture.store.paths.manifest_path()).unwrap();
        let operation = if update {
            fixture.request(ToolUpdateRequest {
                provider: ToolProvider::new("lsp"),
                id: "server".into(),
            })
        } else {
            fixture.request(ToolInstallRequest {
                provider: ToolProvider::new("lsp"),
                id: "server".into(),
            })
        };
        let configuration = fixture.configured(operation);
        assert_eq!(
            std::fs::read(fixture.store.paths.manifest_path()).unwrap(),
            before
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(operation)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<package::Lease>(configuration)
                .is_some()
        );
        fixture.finish(operation);
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(operation)
                .is_some()
        );
        let saved = vmux_tool::ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
        assert!(
            saved
                .packages
                .get("lsp")
                .is_some_and(|packages| packages.iter().any(|package| package == "server"))
        );
        assert!(
            saved
                .packages
                .get("other")
                .is_some_and(|packages| packages.iter().any(|package| package == "preserved"))
        );
        let binary =
            ManagedBinPath::from((&fixture.packages, &PackageName::try_from("server").unwrap()))
                .0
                .unwrap();
        let output = std::process::Command::new(binary).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"language-ready");
    }
}

#[test]
fn canceled_or_replaced_configuration_preserves_committed_declarations() {
    for interruption in ["cancel", "profile", "catalog", "provider", "requester"] {
        let mut fixture = Fixture::new();
        let before = std::fs::read(fixture.store.paths.manifest_path()).unwrap();
        let operation = fixture.request(ToolInstallRequest {
            provider: ToolProvider::new("lsp"),
            id: "server".into(),
        });
        fixture.configured(operation);
        match interruption {
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(operation)
                    .insert(OperationState::Canceled);
            }
            "profile" => {
                let paths = ProfilePaths::at(
                    Profile::named("replacement"),
                    fixture.directory.path().join("replacement-data"),
                );
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.profile)
                    .insert(ProfileDirectories(paths));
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
            "requester" => {
                fixture.app.world_mut().despawn(operation);
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        fixture.finish(operation);
        assert_eq!(
            std::fs::read(fixture.store.paths.manifest_path()).unwrap(),
            before,
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ToolOperationSucceeded>(operation)
                .is_none(),
            "{interruption}"
        );
        let world = fixture.app.world_mut();
        assert!(
            world
                .query::<&package::Lease>()
                .iter(world)
                .next()
                .is_none(),
            "{interruption}"
        );
    }
}

#[test]
fn uninstall_preserves_replaced_bin_entries_and_commits_forget_after_native_removal() {
    let mut fixture = Fixture::new();
    let name = PackageName::try_from("server").unwrap();
    let package_dir = PackageDir::from((&fixture.packages, &name)).0;
    let bin_dir = PackageLayout::from(&fixture.packages).bin_dir;
    std::fs::create_dir_all(&package_dir).unwrap();
    std::fs::write(package_dir.join("server"), b"installed package").unwrap();
    ReceiptWritten::try_from((
        &fixture.packages,
        &name,
        &Receipt {
            name: name.clone(),
            version: Some("1".into()),
            source_id: "fixture".into(),
            bin: std::collections::BTreeMap::from([(
                name.clone(),
                super::super::package_path::PackagePath::try_from("server").unwrap(),
            )]),
        },
    ))
    .unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::write(bin_dir.join("server"), b"foreign replacement").unwrap();
    let mut manifest =
        vmux_tool::ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
    manifest = std::mem::take(&mut manifest).with_package("lsp", "server", true);
    fixture.store.paths.write_manifest(&manifest).unwrap();
    let operation = fixture.request(ToolUninstallRequest {
        provider: ToolProvider::new("lsp"),
        id: "server".into(),
    });
    fixture.configured(operation);
    fixture.finish(operation);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(operation)
            .is_some()
    );
    assert!(!package_dir.exists());
    assert_eq!(
        std::fs::read(bin_dir.join("server")).unwrap(),
        b"foreign replacement"
    );
    let saved = vmux_tool::ToolsManifest::read(&fixture.store.paths.manifest_path()).unwrap();
    assert!(
        !saved
            .packages
            .get("lsp")
            .is_some_and(|packages| packages.iter().any(|package| package == "server"))
    );
    assert!(
        saved
            .packages
            .get("other")
            .is_some_and(|packages| packages.iter().any(|package| package == "preserved"))
    );
}

#[test]
fn a_pending_configuration_holds_the_package_scope_against_another_native_mutation() {
    let mut fixture = Fixture::new();
    let operation = fixture.request(ToolInstallRequest {
        provider: ToolProvider::new("lsp"),
        id: "server".into(),
    });
    fixture.configured(operation);
    let other = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("lsp.competing.removal").unwrap(),
            OperationRetained,
            removal::PendingRemoval {
                store: fixture.packages.clone(),
                name: PackageName::try_from("server").unwrap(),
            },
        ))
        .id();
    for _ in 0..3 {
        fixture.app.update();
    }
    assert!(
        fixture
            .app
            .world()
            .get::<removal::Completed>(other)
            .is_none()
    );
    assert!(
        PackageDir::from((&fixture.packages, &PackageName::try_from("server").unwrap()))
            .0
            .exists()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(other)
        .insert(OperationState::Canceled);
    fixture.app.update();
    fixture.finish(operation);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(operation)
            .is_some()
    );
    assert!(
        ManagedBinPath::from((&fixture.packages, &PackageName::try_from("server").unwrap()))
            .0
            .is_some()
    );
}

#[derive(Resource)]
struct Invalidation(Entity);

fn invalidate_after_backup(
    trigger: On<Add<vmux_os::installer::activation_io::BackupOutcome>>,
    receipts: Query<&vmux_os::installer::activation_io::BackupOutcome>,
    mut catalogs: Query<&mut Catalog>,
    invalidation: Option<Res<Invalidation>>,
) {
    let Some(invalidation) = invalidation else {
        return;
    };
    if let Ok(vmux_os::installer::activation_io::BackupOutcome(Ok(backup))) =
        receipts.get(trigger.event_target())
        && backup.0
    {
        catalogs.get_mut(invalidation.0).unwrap().revision += 1;
    }
}

#[test]
fn a_replaced_catalog_after_backup_restores_the_previous_package_before_commit() {
    let mut fixture = Fixture::new();
    fixture.app.insert_resource(Invalidation(fixture.catalog));
    let previous =
        PackageDir::from((&fixture.packages, &PackageName::try_from("server").unwrap())).0;
    std::fs::create_dir_all(&previous).unwrap();
    std::fs::write(previous.join("sentinel"), b"previous package").unwrap();
    let before = std::fs::read(fixture.store.paths.manifest_path()).unwrap();
    let operation = fixture.request(ToolInstallRequest {
        provider: ToolProvider::new("lsp"),
        id: "server".into(),
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture.app.world().get::<OperationState>(operation) == Some(&OperationState::Canceled) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "catalog invalidation did not cancel installation"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    fixture.finish(operation);
    assert_eq!(
        std::fs::read(previous.join("sentinel")).unwrap(),
        b"previous package"
    );
    assert_eq!(
        std::fs::read(fixture.store.paths.manifest_path()).unwrap(),
        before
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(operation)
            .is_none()
    );
}
