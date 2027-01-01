use std::collections::BTreeMap;
use std::fs;
use std::mem;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::OperationBundle;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_tool::OperationSucceeded;

use super::*;
use crate::dotfiles::ImportedDotfiles;

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    store: Store,
    source: Entity,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((
            directory.path().join("config"),
            directory.path().join("home"),
        ));
        <()>::try_from(vmux_tool::ManifestWrite(
            &store.paths,
            &ToolsManifest::default(),
        ))
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_manifest::RegistryPlugin,
            vmux_job::JobsPlugin,
            crate::cli_tools::ToolCliPlugin,
        ));
        let source = app.world_mut().spawn(store.clone()).id();
        Self {
            app,
            directory,
            store,
            source,
        }
    }

    fn input(&self) -> PathBuf {
        let input = self.directory.path().join("input");
        fs::create_dir_all(input.join("shell/.config/empty")).unwrap();
        fs::write(input.join("shell/.config/editor"), [0, 1, 255, 13, 10]).unwrap();
        fs::write(input.join("shell/.zshrc"), b"shell").unwrap();
        fs::create_dir_all(input.join("editor")).unwrap();
        fs::write(input.join("editor/.editor"), b"editor").unwrap();
        input
    }

    fn import(&mut self, path: PathBuf) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.physical.import").unwrap(),
                ToolStoreTarget::new(self.source),
                ImportDotfiles::new(path),
            ))
            .id()
    }

    fn finish(&mut self, request: Entity) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.update();
            let pending = self
                .app
                .world_mut()
                .query::<&Work>()
                .iter(self.app.world())
                .any(|work| work.requester == request);
            if !pending
                && (self.app.world().get_entity(request).is_err()
                    || self.app.world().get::<OperationFinished>(request).is_some())
            {
                return;
            }
            assert!(Instant::now() < deadline, "physical import did not drain");
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn physical_import_copies_all_packages_before_committing_and_cleans_staging() {
    let mut fixture = Fixture::new();
    let brewfile = fixture.store.paths.config_dir.join("tools/Brewfile");
    let expected = b"# preserve comments\nbrew \"kept\", link: false";
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((
        mem::take(&mut manifest),
        "homebrew-formula",
        "kept",
        true,
    ));
    <()>::try_from(vmux_tool::ManifestWrite(&fixture.store.paths, &manifest)).unwrap();
    fs::create_dir_all(fixture.store.paths.config_dir.join("tools")).unwrap();
    fs::write(&brewfile, expected).unwrap();
    let input = fixture.input();
    let request = fixture.import(input.clone());
    fixture.finish(request);
    assert_eq!(fs::read(&brewfile).unwrap(), expected);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationSucceeded>(request)
            .is_some(),
        "{:?}",
        fixture.app.world().get::<OperationFailed>(request)
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ImportedDotfiles>(request)
            .unwrap()
            .packages,
        2
    );
    assert_eq!(
        fs::read(
            fixture
                .store
                .paths
                .config_dir
                .join("tools/dotfiles")
                .join("shell/.config/editor")
        )
        .unwrap(),
        [0, 1, 255, 13, 10]
    );
    assert!(
        fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("shell/.config/empty")
            .is_dir()
    );
    assert_eq!(fs::read(input.join("shell/.zshrc")).unwrap(), b"shell");
    assert_eq!(
        ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
            .unwrap()
            .dotfiles
            .packages,
        ["editor", "shell"]
    );
    let mut names: Vec<_> = fs::read_dir(fixture.store.paths.config_dir.join("tools/dotfiles"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["editor", "shell"]);
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn cancellation_after_activation_rolls_back_packages_and_releases_the_store() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        let input = fixture.input();
        let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
        let request = fixture.import(input.clone());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("editor/.editor")
            .exists()
        {
            fixture.app.update();
            assert!(Instant::now() < deadline, "package did not activate");
            thread::sleep(Duration::from_millis(1));
        }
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
                    .insert(Store::from((
                        fixture.directory.path().join("replacement"),
                        fixture.store.paths.home.clone(),
                    )));
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        fixture.finish(request);
        assert_eq!(
            fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            before,
            "{interruption}"
        );
        assert_eq!(fs::read(input.join("editor/.editor")).unwrap(), b"editor");
        assert!(
            fs::read_dir(fixture.store.paths.config_dir.join("tools/dotfiles"))
                .unwrap()
                .next()
                .is_none(),
            "{interruption}"
        );
        assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
        assert!(
            fixture
                .app
                .world()
                .get::<ImportedDotfiles>(request)
                .is_none()
        );
    }
}

#[cfg(unix)]
#[test]
fn unsupported_tree_entries_refuse_before_staging_or_persistence() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    symlink(
        input.join("editor/.editor"),
        input.join("shell/unsupported"),
    )
    .unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture.import(input);
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(
        !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .exists()
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn physical_import_refuses_occupied_targets_without_partial_copy_or_configuration() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let foreign = fixture
        .store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("shell");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("keep"), b"foreign").unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture.import(input);
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert_eq!(fs::read(foreign.join("keep")).unwrap(), b"foreign");
    assert!(
        !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("editor")
            .exists()
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn queued_import_cancellation_drains_without_copying_or_saving() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let lease = vmux_tool::Lease::try_from(&fixture.store.execution).unwrap();
    let request = fixture.import(input);
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .entity_mut(request)
        .insert(OperationState::Canceled);
    fixture.finish(request);
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(
        !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .exists()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ImportedDotfiles>(request)
            .is_none()
    );
    drop(lease);
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn failed_save_before_publication_returns_packages_without_configuration_retry() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let manifest = fixture.store.paths.config_dir.join("tools.ron");
    let blocked = manifest.clone();
    fixture.app.add_observer(move |_: On<Add<Saving>>| {
        fs::remove_file(&blocked).unwrap();
        fs::create_dir(&blocked).unwrap();
    });
    let request = fixture.import(input.clone());
    fixture.finish(request);
    assert!(manifest.is_dir());
    assert!(
        !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("editor")
            .exists()
    );
    assert!(
        !fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("shell")
            .exists()
    );
    assert_eq!(fs::read(input.join("editor/.editor")).unwrap(), b"editor");
    assert_eq!(fs::read(input.join("shell/.zshrc")).unwrap(), b"shell");
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ImportedDotfiles>(request)
            .is_none()
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
    assert!(
        fs::read_dir(fixture.store.paths.config_dir.join("tools"))
            .unwrap()
            .all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".vmux-")
            })
    );
}

#[test]
fn cli_waits_for_published_configuration_recovery_after_packages_return() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let manifest = fixture.store.paths.config_dir.join("tools.ron");
    let before = ToolsManifest::try_from(&manifest).unwrap();
    fixture.app.add_observer(
        |trigger: On<Add<Saving>>, work: Query<&Work>, mut commands: Commands| {
            commands
                .entity(work.get(trigger.event_target()).unwrap().requester)
                .insert(OperationState::Canceled);
        },
    );
    let blocked = manifest.clone();
    fixture
        .app
        .add_observer(move |_: On<Add<ConfigurationPublished>>| {
            fs::remove_file(&blocked).unwrap();
            fs::create_dir(&blocked).unwrap();
        });
    let request = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            CliInvocation {
                command: "tool.import.dotfiles".into(),
                arguments: BTreeMap::from([("path".into(), vec![input.clone().into_os_string()])]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        fixture.app.update();
        if manifest.is_dir()
            && !fixture
                .store
                .paths
                .config_dir
                .join("tools/dotfiles")
                .join("editor")
                .exists()
            && !fixture
                .store
                .paths
                .config_dir
                .join("tools/dotfiles")
                .join("shell")
                .exists()
            && fixture
                .app
                .world()
                .get::<OperationFailed>(request)
                .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "blocked configuration prevented package return"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(fixture.app.world().get::<CliOutcome>(request).is_none());
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_err());
    assert_eq!(fs::read(input.join("editor/.editor")).unwrap(), b"editor");
    fs::remove_dir(&manifest).unwrap();
    fixture.finish(request);
    while fixture.app.world().get::<CliOutcome>(request).is_none() {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "CLI did not complete after recovery"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        fixture
            .app
            .world()
            .get::<CliOutcome>(request)
            .unwrap()
            .0
            .is_err()
    );
    assert_eq!(ToolsManifest::try_from(&manifest).unwrap(), before);
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn owner_changes_after_commit_refuse_delivery_and_preserve_the_committed_import() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        let input = fixture.input();
        let request = fixture.import(input);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            fixture.app.update();
            if fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<Committed>>()
                .iter(fixture.app.world())
                .next()
                .is_some()
            {
                break;
            }
            assert!(Instant::now() < deadline, "import did not commit");
            thread::sleep(Duration::from_millis(1));
        }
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
                    .insert(Store::from((
                        fixture.directory.path().join("replacement"),
                        fixture.store.paths.home.clone(),
                    )));
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        fixture.finish(request);
        assert_eq!(
            ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
                .unwrap()
                .dotfiles
                .packages,
            ["editor", "shell"],
            "{interruption}"
        );
        assert_eq!(
            fs::read(
                fixture
                    .store
                    .paths
                    .config_dir
                    .join("tools/dotfiles")
                    .join("shell/.zshrc")
            )
            .unwrap(),
            b"shell"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ImportedDotfiles>(request)
                .is_none(),
            "{interruption}"
        );
        assert!(
            vmux_tool::Lease::try_from(&fixture.store.execution).is_ok(),
            "{interruption}"
        );
    }
}

#[test]
fn rollback_preserves_a_replaced_package_and_holds_the_lease_until_retry() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture.import(input.clone());
    let package = fixture
        .store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("editor");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !package.join(".editor").exists() {
        fixture.app.update();
        assert!(Instant::now() < deadline, "package did not activate");
        thread::sleep(Duration::from_millis(1));
    }
    let held = fixture.directory.path().join("held");
    fs::rename(&package, &held).unwrap();
    fs::create_dir(&package).unwrap();
    fs::write(package.join("keep"), b"foreign").unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(request)
        .insert(OperationState::Canceled);
    let retry = fixture.import(input);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<CleanupFailed>>()
            .iter(fixture.app.world())
            .next()
            .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "rollback did not refuse the replacement"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(fs::read(package.join("keep")).unwrap(), b"foreign");
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_err());
    fs::rename(&package, fixture.directory.path().join("foreign")).unwrap();
    fs::rename(held, &package).unwrap();
    fixture.finish(request);
    fixture.finish(retry);
    assert!(
        fixture
            .app
            .world()
            .get::<ImportedDotfiles>(request)
            .is_none()
    );
    assert!(fixture.app.world().get::<ImportedDotfiles>(retry).is_some());
    assert_eq!(
        fs::read(fixture.directory.path().join("foreign/keep")).unwrap(),
        b"foreign"
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}
