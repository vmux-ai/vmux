use super::*;
use crate::dotfiles::ImportedDotfiles;
use std::time::{Duration, Instant};
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_tool::ToolOperationSucceeded;

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    store: ToolStore,
    source: Entity,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        vmux_tool::ToolsManifestOps(&ToolsManifest::default())
            .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
            .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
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
        std::fs::create_dir_all(input.join("shell/.config/empty")).unwrap();
        std::fs::write(input.join("shell/.config/editor"), [0, 1, 255, 13, 10]).unwrap();
        std::fs::write(input.join("shell/.zshrc"), b"shell").unwrap();
        std::fs::create_dir_all(input.join("editor")).unwrap();
        std::fs::write(input.join("editor/.editor"), b"editor").unwrap();
        input
    }

    fn import(&mut self, path: PathBuf) -> Entity {
        self.app
            .world_mut()
            .spawn((
                Operation::bundle("test.physical.import").unwrap(),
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
                    || self
                        .app
                        .world()
                        .get::<ToolOperationFinished>(request)
                        .is_some())
            {
                return;
            }
            assert!(Instant::now() < deadline, "physical import did not drain");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn physical_import_copies_all_packages_before_committing_and_cleans_staging() {
    let mut fixture = Fixture::new();
    let brewfile = vmux_tool::ToolStoreOps(&fixture.store).brewfile_path();
    let expected = b"# preserve comments\nbrew \"kept\", link: false";
    let mut manifest = ToolsManifest::default();
    vmux_tool::ToolsManifestMut(&mut manifest).set_package("homebrew-formula", "kept", true);
    vmux_tool::ToolsManifestOps(&manifest)
        .write_to(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
        .unwrap();
    std::fs::create_dir_all(vmux_tool::ToolStoreOps(&fixture.store).root()).unwrap();
    std::fs::write(&brewfile, expected).unwrap();
    let input = fixture.input();
    let request = fixture.import(input.clone());
    fixture.finish(request);
    assert_eq!(std::fs::read(&brewfile).unwrap(), expected);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(request)
            .is_some(),
        "{:?}",
        fixture.app.world().get::<ToolOperationFailed>(request)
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
        std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .dotfiles_dir()
                .join("shell/.config/editor")
        )
        .unwrap(),
        [0, 1, 255, 13, 10]
    );
    assert!(
        vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("shell/.config/empty")
            .is_dir()
    );
    assert_eq!(std::fs::read(input.join("shell/.zshrc")).unwrap(), b"shell");
    assert_eq!(
        ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .dotfiles
            .packages,
        ["editor", "shell"]
    );
    let mut names: Vec<_> =
        std::fs::read_dir(vmux_tool::ToolStoreOps(&fixture.store).dotfiles_dir())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
    names.sort();
    assert_eq!(names, ["editor", "shell"]);
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn cancellation_after_activation_rolls_back_packages_and_releases_the_store() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        let input = fixture.input();
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let request = fixture.import(input.clone());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("editor/.editor")
            .exists()
        {
            fixture.app.update();
            assert!(Instant::now() < deadline, "package did not activate");
            std::thread::sleep(Duration::from_millis(1));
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
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        vmux_tool::ToolStoreOps(&fixture.store).home(),
                    ));
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        fixture.finish(request);
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before,
            "{interruption}"
        );
        assert_eq!(
            std::fs::read(input.join("editor/.editor")).unwrap(),
            b"editor"
        );
        assert!(
            std::fs::read_dir(vmux_tool::ToolStoreOps(&fixture.store).dotfiles_dir())
                .unwrap()
                .next()
                .is_none(),
            "{interruption}"
        );
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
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
    std::os::unix::fs::symlink(
        input.join("editor/.editor"),
        input.join("shell/unsupported"),
    )
    .unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture.import(input);
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .exists()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn physical_import_refuses_occupied_targets_without_partial_copy_or_configuration() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let foreign = vmux_tool::ToolStoreOps(&fixture.store)
        .dotfiles_dir()
        .join("shell");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("keep"), b"foreign").unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture.import(input);
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert_eq!(std::fs::read(foreign.join("keep")).unwrap(), b"foreign");
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("editor")
            .exists()
    );
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn queued_import_cancellation_drains_without_copying_or_saving() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let lease = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
    let request = fixture.import(input);
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .entity_mut(request)
        .insert(OperationState::Canceled);
    fixture.finish(request);
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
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
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn failed_save_before_publication_returns_packages_without_configuration_retry() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let manifest = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    let blocked = manifest.clone();
    fixture.app.add_observer(move |_: On<Add<Saving>>| {
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir(&blocked).unwrap();
    });
    let request = fixture.import(input.clone());
    fixture.finish(request);
    assert!(manifest.is_dir());
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("editor")
            .exists()
    );
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("shell")
            .exists()
    );
    assert_eq!(
        std::fs::read(input.join("editor/.editor")).unwrap(),
        b"editor"
    );
    assert_eq!(std::fs::read(input.join("shell/.zshrc")).unwrap(), b"shell");
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<ImportedDotfiles>(request)
            .is_none()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert!(
        std::fs::read_dir(vmux_tool::ToolStoreOps(&fixture.store).root())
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
    let manifest = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    let before = ToolsManifest::read(&manifest).unwrap();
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
            std::fs::remove_file(&blocked).unwrap();
            std::fs::create_dir(&blocked).unwrap();
        });
    let request = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            CliInvocation {
                command: "tool.import.dotfiles".into(),
                arguments: std::collections::BTreeMap::from([(
                    "path".into(),
                    vec![input.clone().into_os_string()],
                )]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        fixture.app.update();
        if manifest.is_dir()
            && !vmux_tool::ToolStoreOps(&fixture.store)
                .dotfiles_dir()
                .join("editor")
                .exists()
            && !vmux_tool::ToolStoreOps(&fixture.store)
                .dotfiles_dir()
                .join("shell")
                .exists()
            && fixture
                .app
                .world()
                .get::<ToolOperationFailed>(request)
                .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "blocked configuration prevented package return"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(fixture.app.world().get::<CliResult>(request).is_none());
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    assert_eq!(
        std::fs::read(input.join("editor/.editor")).unwrap(),
        b"editor"
    );
    std::fs::remove_dir(&manifest).unwrap();
    fixture.finish(request);
    while fixture.app.world().get::<CliResult>(request).is_none() {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "CLI did not complete after recovery"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        fixture
            .app
            .world()
            .get::<CliResult>(request)
            .unwrap()
            .0
            .is_err()
    );
    assert_eq!(ToolsManifest::read(&manifest).unwrap(), before);
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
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
            std::thread::sleep(Duration::from_millis(1));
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
                    .insert(ToolStore::new(
                        fixture.directory.path().join("replacement"),
                        vmux_tool::ToolStoreOps(&fixture.store).home(),
                    ));
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        fixture.finish(request);
        assert_eq!(
            ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
                .unwrap()
                .dotfiles
                .packages,
            ["editor", "shell"],
            "{interruption}"
        );
        assert_eq!(
            std::fs::read(
                vmux_tool::ToolStoreOps(&fixture.store)
                    .dotfiles_dir()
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
            vmux_tool::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
    }
}

#[test]
fn rollback_preserves_a_replaced_package_and_holds_the_lease_until_retry() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture.import(input.clone());
    let package = vmux_tool::ToolStoreOps(&fixture.store)
        .dotfiles_dir()
        .join("editor");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !package.join(".editor").exists() {
        fixture.app.update();
        assert!(Instant::now() < deadline, "package did not activate");
        std::thread::sleep(Duration::from_millis(1));
    }
    let held = fixture.directory.path().join("held");
    std::fs::rename(&package, &held).unwrap();
    std::fs::create_dir(&package).unwrap();
    std::fs::write(package.join("keep"), b"foreign").unwrap();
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(std::fs::read(package.join("keep")).unwrap(), b"foreign");
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    std::fs::rename(&package, fixture.directory.path().join("foreign")).unwrap();
    std::fs::rename(held, &package).unwrap();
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
        std::fs::read(fixture.directory.path().join("foreign/keep")).unwrap(),
        b"foreign"
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}
