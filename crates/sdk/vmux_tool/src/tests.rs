use std::fs;
use std::mem;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::Entity;
use vmux_ecs::{AsyncTask, OperationState, TaskOutcome};

use super::*;
use crate::state::{ImportRequest, Provider};

struct TaskFixture {
    app: App,
    pool: bevy_tasks::TaskPool,
    store: Entity,
    _directory: tempfile::TempDir,
}

impl TaskFixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            ToolRuntimePlugin,
            npm::NpmToolPlugin,
        ));
        app.update();
        let store = app
            .world_mut()
            .spawn(Store::from((directory.path(), directory.path())))
            .id();
        Self {
            app,
            pool: bevy_tasks::TaskPoolBuilder::new().num_threads(1).build(),
            store,
            _directory: directory,
        }
    }

    fn failing(&mut self) -> Entity {
        let task = self
            .pool
            .spawn(async { Err::<ImportedNpmManifest, _>("late failure".to_string()) });
        let entity = self
            .app
            .world_mut()
            .spawn((
                OperationSpec(ImportRequest {
                    provider: Provider::new("npm"),
                    value: String::new(),
                }),
                ToolStoreTarget::new(self.store),
                AsyncTask::from(task),
            ))
            .id();
        self.app.world_mut().flush();
        entity
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.app.update();
        }
    }

    fn import(&mut self, path: &Path, canceled: bool) -> Entity {
        let provider = self
            .app
            .world_mut()
            .query::<(Entity, &ProviderBinding)>()
            .iter(self.app.world())
            .find_map(|(entity, binding)| (binding.index == 2).then_some(entity))
            .unwrap();
        let mut operation = self.app.world_mut().spawn((
            OperationSpec(ImportRequest {
                provider: Provider::new("npm"),
                value: path.to_string_lossy().into_owned(),
            }),
            ToolStoreTarget::new(self.store),
            ToolProviderTarget::new(provider),
        ));
        if canceled {
            operation.insert(OperationState::Canceled);
        }
        let entity = operation.id();
        self.app.world_mut().flush();
        entity
    }

    fn writing(&mut self) -> (Entity, SyncSender<()>, Receiver<()>) {
        let store = self.app.world().get::<Store>(self.store).unwrap().clone();
        let lease = crate::Lease::try_from(&store.execution).unwrap();
        let path = store.paths.config_dir.join("tools.ron");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut manifest = ToolsManifest::default();
        manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "first", true));
        let bytes = String::try_from(&manifest).unwrap();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let task = self.pool.spawn(async move {
            let _lease = lease;
            started_tx.send(()).map_err(|error| error.to_string())?;
            release_rx
                .recv_timeout(Duration::from_secs(5))
                .map_err(|error| error.to_string())?;
            fs::write(path, bytes).map_err(|error| error.to_string())?;
            Err::<ImportedNpmManifest, _>("canceled writer finished".to_string())
        });
        let entity = self
            .app
            .world_mut()
            .spawn((
                OperationSpec(ImportRequest {
                    provider: Provider::new("npm"),
                    value: String::new(),
                }),
                ToolStoreTarget::new(self.store),
                AsyncTask::from(task),
            ))
            .id();
        self.app.world_mut().flush();
        (entity, release_tx, started_rx)
    }

    fn finish(&mut self, entity: Entity) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if self.app.world().get::<OperationSucceeded>(entity).is_some() {
                return;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn canceled_requests_never_start_adapter_writes() {
    let mut fixture = TaskFixture::new();
    let path = fixture._directory.path().join("package.json");
    fs::write(&path, r#"{"dependencies":{"typescript":"^5"}}"#).unwrap();
    let entity = fixture.import(&path, true);
    fixture.settle();
    let store = fixture.app.world().get::<Store>(fixture.store).unwrap();
    assert!(!store.paths.config_dir.join("tools.ron").exists());
    assert!(!bool::from(&store.execution));
    assert_eq!(
        fixture.app.world().get::<OperationState>(entity),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn canceled_blocking_writers_keep_the_store_lease_until_they_finish() {
    let mut fixture = TaskFixture::new();
    let path = fixture._directory.path().join("package.json");
    fs::write(&path, r#"{"dependencies":{"second":"^1"}}"#).unwrap();
    let (first, release, started) = fixture.writing();
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(first)
        .insert(OperationState::Canceled);
    fixture.settle();
    let fresh_store = Store::from((fixture._directory.path(), fixture._directory.path()));
    fixture.store = fixture.app.world_mut().spawn(fresh_store).id();
    let second = fixture.import(&path, false);
    fixture.settle();
    assert!(
        fixture
            .app
            .world()
            .get::<AsyncTask<Result<ImportedNpmManifest, String>>>(second)
            .is_none()
    );
    let store = fixture.app.world().get::<Store>(fixture.store).unwrap();
    assert!(bool::from(&store.execution));
    assert!(!store.paths.config_dir.join("tools.ron").exists());
    release.send(()).unwrap();
    fixture.finish(second);
    let store = fixture.app.world().get::<Store>(fixture.store).unwrap();
    assert_eq!(
        ToolsManifest::try_from(store.paths.config_dir.join("tools.ron").as_path())
            .unwrap()
            .packages["npm"],
        ["first", "second"]
    );
    assert!(!bool::from(&store.execution));
    assert_eq!(
        fixture.app.world().get::<OperationState>(first),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get::<OperationFailed>(first).is_none());
}

#[test]
fn helper_imports_complete_without_operation_state() {
    let mut fixture = TaskFixture::new();
    let path = fixture._directory.path().join("package.json");
    fs::write(&path, r#"{"dependencies":{"typescript":"^5"}}"#).unwrap();
    let entity = fixture
        .app
        .world_mut()
        .spawn((
            npm::ImportNpmManifest { path },
            StoreOperation,
            ToolStoreTarget::new(fixture.store),
        ))
        .id();
    fixture.finish(entity);
    let store = fixture.app.world().get::<Store>(fixture.store).unwrap();
    assert_eq!(
        ToolsManifest::try_from(store.paths.config_dir.join("tools.ron").as_path())
            .unwrap()
            .packages["npm"],
        ["typescript"]
    );
    assert!(fixture.app.world().get::<OperationState>(entity).is_none());
}

#[test]
fn canceled_tool_work_cannot_publish_a_late_failure_or_hold_the_store_slot() {
    let mut fixture = TaskFixture::new();
    let entity = fixture.failing();
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .insert(OperationState::Canceled);
    fixture.settle();
    assert_eq!(
        fixture.app.world().get::<OperationState>(entity),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get::<OperationFailed>(entity).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<OperationSucceeded>(entity)
            .is_none()
    );
    assert!(fixture.app.world().get::<ToolStoreTarget>(entity).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<AsyncTask<Result<ImportedNpmManifest, String>>>(entity)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<TaskOutcome<Result<ImportedNpmManifest, String>>>(entity)
            .is_none()
    );
}

#[test]
fn losing_the_target_store_cancels_work_before_its_result_is_adopted() {
    let mut fixture = TaskFixture::new();
    let entity = fixture.failing();
    fixture.app.world_mut().entity_mut(fixture.store).despawn();
    fixture.settle();
    assert_eq!(
        fixture.app.world().get::<OperationState>(entity),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get::<OperationFailed>(entity).is_none());
    assert!(fixture.app.world().get::<ToolStoreTarget>(entity).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<AsyncTask<Result<ImportedNpmManifest, String>>>(entity)
            .is_none()
    );
}

#[test]
fn manifest_roundtrip_normalizes_packages() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("tools.ron");
    let mut manifest = ToolsManifest::default();
    manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "typescript", true));
    manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "eslint", true));
    manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "typescript", true));
    manifest = ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    String::try_from(&manifest)
        .and_then(|source| {
            vmux_path::AtomicPublication::from((path.as_ref(), source.as_bytes()))
                .result
                .map_err(|error| error.to_string())
        })
        .unwrap();

    let loaded = ToolsManifest::try_from(path.as_path()).unwrap();
    assert_eq!(loaded.packages["npm"], ["eslint", "typescript"]);
    assert_eq!(loaded.dotfiles.packages, ["shell"]);
}

#[test]
fn manifest_omits_empty_sections() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("tools.ron");
    let mut manifest = ToolsManifest::default();
    manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "typescript", true));

    String::try_from(&manifest)
        .and_then(|source| {
            vmux_path::AtomicPublication::from((path.as_ref(), source.as_bytes()))
                .result
                .map_err(|error| error.to_string())
        })
        .unwrap();

    let source = fs::read_to_string(path).unwrap();
    assert!(source.contains("packages:"));
    assert!(!source.contains("mcp"));
    assert!(!source.contains("dotfiles:"));
}

#[test]
fn unsupported_manifest_versions_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("tools.ron");
    fs::write(&path, "(version: 2)\n").unwrap();
    assert_eq!(
        ToolsManifest::try_from(path.as_path()).unwrap_err(),
        ToolsManifestError::UnsupportedVersion(2)
    );
}

#[test]
fn legacy_tools_toml_migrates_packages_dotfiles_and_mcp_idempotently() {
    let temp = tempfile::tempdir().unwrap();
    let config_dir = temp.path().join("config");
    let tools_dir = config_dir.join("tools");
    fs::create_dir_all(&tools_dir).unwrap();
    fs::write(
        tools_dir.join("tools.toml"),
        "version = 1\n\
         [packages]\n\
         homebrew-formula = [\"ripgrep\"]\n\
         npm = [\"typescript\"]\n\
         [dotfiles]\n\
         packages = [\"shell\"]\n\
         [mcp.servers.context7]\n\
         transport = \"http\"\n\
         url = \"https://mcp.context7.com/mcp\"\n\
         [mcp.servers.filesystem]\n\
         transport = \"stdio\"\n\
         command = \"npx\"\n\
         args = [\"-y\", \"@modelcontextprotocol/server-filesystem\"]\n",
    )
    .unwrap();

    let manifest = ToolsManifest::try_from(config_dir.join("tools.ron").as_path()).unwrap();
    assert_eq!(manifest.packages["homebrew-formula"], ["ripgrep"]);
    assert_eq!(manifest.packages["npm"], ["typescript"]);
    assert_eq!(manifest.dotfiles.packages, ["shell"]);
    assert!(config_dir.join("tools.ron").is_file());
    assert!(!tools_dir.join("tools.toml").exists());
    assert!(tools_dir.join("tools.toml.migrated").is_file());

    let mcp = fs::read_to_string(config_dir.join("mcp.ron")).unwrap();
    assert!(mcp.contains("\"context7\""));
    assert!(mcp.contains("\"filesystem\""));

    let mut updated = manifest.clone();
    updated = ToolsManifest::from((mem::take(&mut updated), "npm", "eslint", true));
    String::try_from(&updated)
        .and_then(|source| {
            vmux_path::AtomicPublication::from((
                (config_dir.join("tools.ron")).as_ref(),
                source.as_bytes(),
            ))
            .result
            .map_err(|error| error.to_string())
        })
        .unwrap();
    let reloaded = ToolsManifest::try_from(config_dir.join("tools.ron").as_path()).unwrap();
    assert_eq!(reloaded.packages["npm"], ["eslint", "typescript"]);
}

#[test]
fn corrupt_legacy_tools_toml_falls_back_to_defaults_without_deleting_legacy_file() {
    let temp = tempfile::tempdir().unwrap();
    let config_dir = temp.path().join("config");
    let tools_dir = config_dir.join("tools");
    fs::create_dir_all(&tools_dir).unwrap();
    let legacy = tools_dir.join("tools.toml");
    fs::write(&legacy, "version = [broken toml").unwrap();

    let manifest = ToolsManifest::try_from(config_dir.join("tools.ron").as_path()).unwrap();
    assert_eq!(manifest, ToolsManifest::default());
    assert!(!config_dir.join("tools.ron").exists());
    assert_eq!(
        fs::read_to_string(&legacy).unwrap(),
        "version = [broken toml"
    );
}

#[test]
fn brewfile_import_separates_formulae_and_casks() {
    let imported = BrewfileImport::from(
        r#"
tap "homebrew/cask-fonts"
brew "ripgrep"
brew 'openssl@3', link: false
cask "ghostty"
brew "ripgrep"
"#,
    );

    assert_eq!(imported.formulae, ["openssl@3", "ripgrep"]);
    assert_eq!(imported.casks, ["ghostty"]);
}

#[test]
fn npm_import_combines_runtime_development_and_optional_dependencies() {
    let imported = NpmManifest::parse(
        r#"{
            "dependencies": {"typescript": "^5"},
            "devDependencies": {"eslint": "^9"},
            "optionalDependencies": {"prettier": "^3"},
            "peerDependencies": {"react": "^19"}
        }"#,
    )
    .unwrap();

    assert_eq!(imported.packages, ["eslint", "prettier", "typescript"]);
}

#[test]
fn npm_provider_routes_request_and_updates_the_target_store() {
    let temp = tempfile::tempdir().unwrap();
    let package_json = temp.path().join("package.json");
    fs::write(&package_json, r#"{"dependencies":{"typescript":"^5"}}"#).unwrap();
    let store = Store::from((temp.path(), temp.path()));
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_job::JobsPlugin,
        ToolRuntimePlugin,
        npm::NpmToolPlugin,
    ));
    app.update();
    let provider = {
        let mut providers = app.world_mut().query::<(Entity, &ProviderBinding)>();
        providers
            .iter(app.world())
            .find_map(|(entity, binding)| (binding.index == 2).then_some(entity))
            .unwrap()
    };
    let store_entity = app.world_mut().spawn(store.clone()).id();
    let operation = app
        .world_mut()
        .spawn((
            OperationSpec(ImportRequest {
                provider: Provider::new("npm"),
                value: package_json.to_string_lossy().into_owned(),
            }),
            ToolStoreTarget::new(store_entity),
            ToolProviderTarget::new(provider),
        ))
        .id();

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        app.update();
        if app.world().get::<OperationSucceeded>(operation).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }

    let output = app
        .world()
        .get::<ImportedNpmManifest>(operation)
        .expect("NPM import did not complete before the deadline");
    assert_eq!(output.packages(), 1);
    assert_eq!(
        app.world().get::<OperationSucceeded>(operation),
        Some(&OperationSucceeded("imported 1 NPM package(s)".to_string())),
    );
    assert!(
        app.world()
            .get::<ExternalToolOperation>(operation)
            .is_none()
    );
    assert_eq!(
        ToolsManifest::try_from(store.paths.config_dir.join("tools.ron").as_path())
            .unwrap()
            .packages["npm"],
        ["typescript"]
    );
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
}

#[test]
fn package_imports_merge_without_removing_existing_desired_state() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::from((temp.path(), temp.path()));
    let manifest_path = store.paths.config_dir.join("tools.ron");
    let brewfile = temp.path().join("Brewfile");
    let package_json = temp.path().join("package.json");
    let mut manifest = ToolsManifest::default();
    manifest = ToolsManifest::from((mem::take(&mut manifest), "npm", "existing", true));
    String::try_from(&manifest)
        .and_then(|source| {
            vmux_path::AtomicPublication::from((manifest_path.as_ref(), source.as_bytes()))
                .result
                .map_err(|error| error.to_string())
        })
        .unwrap();
    fs::write(&brewfile, "tap \"homebrew/cask-fonts\"\n# retained\nbrew \"ripgrep\", link: false\ncask \"ghostty\"\n").unwrap();
    fs::write(&package_json, r#"{"devDependencies":{"eslint":"1"}}"#).unwrap();

    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_job::JobsPlugin,
        ToolRuntimePlugin,
        homebrew::HomebrewToolPlugin,
        npm::NpmToolPlugin,
    ));
    let source = app.world_mut().spawn(store.clone()).id();
    let brew = app
        .world_mut()
        .spawn((
            homebrew::ImportBrewfile { path: brewfile },
            StoreOperation,
            ToolStoreTarget::new(source),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<OperationFinished>(brew).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "Brewfile import did not drain");
        thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().get::<OperationFailed>(brew).is_none());
    assert_eq!(
        fs::read_to_string(store.paths.config_dir.join("tools/Brewfile")).unwrap(),
        "tap \"homebrew/cask-fonts\"\n# retained\nbrew \"ripgrep\", link: false\ncask \"ghostty\"\n"
    );

    let npm = app
        .world_mut()
        .spawn((
            npm::ImportNpmManifest { path: package_json },
            StoreOperation,
            ToolStoreTarget::new(source),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<OperationFinished>(npm).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "NPM import did not drain");
        thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().get::<OperationFailed>(npm).is_none());
    let loaded = ToolsManifest::try_from(manifest_path.as_path()).unwrap();
    assert_eq!(loaded.packages["npm"], ["eslint", "existing"]);
    assert_eq!(loaded.packages["homebrew-formula"], ["ripgrep"]);
    assert_eq!(loaded.packages["homebrew-cask"], ["ghostty"]);
}
