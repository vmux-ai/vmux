use std::fs;
use std::mem;
use std::thread;
use std::time::{Duration, Instant};

use bevy_tasks::{IoTaskPool, TaskPoolBuilder};

use super::*;

struct Fixture {
    app: App,
    store: Store,
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((directory.path(), directory.path()));
        let mut app = App::new();
        app.add_plugins(StoragePlugin);
        Self {
            app,
            store,
            directory,
        }
    }

    fn read(&mut self, retain_lease: bool) -> Entity {
        let entity = self
            .app
            .world_mut()
            .spawn((self.store.clone(), ReadSpec { retain_lease }))
            .id();
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.app.world().get::<ReadOutcome>(entity).is_none() {
            self.app.update();
            assert!(Instant::now() < deadline, "storage read did not drain");
            thread::sleep(Duration::from_millis(2));
        }
        entity
    }

    fn write(&mut self, entity: Entity, manifest: ToolsManifest) {
        self.app.world_mut().entity_mut(entity).insert(WriteSpec {
            manifest,
            retain_lease: true,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.app.world().get::<WriteOutcome>(entity).is_none() {
            self.app.update();
            assert!(Instant::now() < deadline, "storage write did not drain");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn canceled_pending_write_preserves_the_committed_manifest() {
    let mut fixture = Fixture::new();
    let mut committed = ToolsManifest::default();
    committed = ToolsManifest::from((mem::take(&mut committed), "npm", "keep", true));
    <()>::try_from(crate::ManifestWrite(&fixture.store.paths, &committed)).unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let entity = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            vmux_ecs::OperationState::Canceled,
            WriteSpec {
                manifest: ToolsManifest::default(),
                retain_lease: false,
            },
        ))
        .id();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<WriteOutcome>(entity)
            .unwrap()
            .0
            .is_err()
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn canceled_storage_work_drains_a_pending_lease_without_writing() {
    for write in [false, true] {
        let mut fixture = Fixture::new();
        let mut committed = ToolsManifest::default();
        committed = ToolsManifest::from((mem::take(&mut committed), "npm", "keep", true));
        <()>::try_from(crate::ManifestWrite(&fixture.store.paths, &committed)).unwrap();
        let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
        fs::create_dir_all(fixture.store.paths.config_dir.join("tools")).unwrap();
        fs::write(
            fixture.store.paths.config_dir.join("tools/Brewfile"),
            "tap 'preserved'\n",
        )
        .unwrap();
        let blocker = crate::Lease::try_from(&fixture.store.execution).unwrap();
        let entity = fixture
            .app
            .world_mut()
            .spawn((fixture.store.clone(), vmux_ecs::OperationState::Running))
            .id();
        if write {
            fixture
                .app
                .world_mut()
                .entity_mut(entity)
                .insert(WriteSpec {
                    manifest: ToolsManifest::default(),
                    retain_lease: false,
                });
        } else {
            fixture.app.world_mut().entity_mut(entity).insert(ReadSpec {
                retain_lease: false,
            });
        }
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<AsyncIoTask<StoreLease>>(entity)
                .is_some()
        );
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(vmux_ecs::OperationState::Canceled);
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<AsyncIoTask<StoreLease>>(entity)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::OperationRetained>(entity)
                .is_some()
        );
        drop(blocker);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            fixture.app.update();
            let completed = if write {
                fixture
                    .app
                    .world()
                    .get::<WriteOutcome>(entity)
                    .map(|result| result.0.is_err())
            } else {
                fixture
                    .app
                    .world()
                    .get::<ReadOutcome>(entity)
                    .map(|result| result.0.is_err())
            };
            if let Some(failed) = completed {
                assert!(failed);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "canceled storage work did not drain"
            );
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            before
        );
        assert_eq!(
            fs::read_to_string(fixture.store.paths.config_dir.join("tools/Brewfile")).unwrap(),
            "tap 'preserved'\n"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<AsyncIoTask<StoreLease>>(entity)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::OperationRetained>(entity)
                .is_none()
        );
        assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
    }
}

#[test]
fn legacy_layout_moves_files_before_reconciling_brewfile() {
    let mut fixture = Fixture::new();
    let legacy = fixture.directory.path().join("registry");
    fs::create_dir_all(legacy.join("dotfiles/shell")).unwrap();
    fs::write(
        legacy.join("registry.toml"),
        "version = 1\n[packages]\nnpm = [\"typescript\"]\n",
    )
    .unwrap();
    fs::write(
        legacy.join("Brewfile"),
        "brew \"ripgrep\"\ncask \"ghostty\"\n",
    )
    .unwrap();
    fs::write(legacy.join("dotfiles/shell/.zshrc"), "export VMUX=1\n").unwrap();
    let entity = fixture.read(false);
    let manifest = fixture
        .app
        .world()
        .get::<ReadOutcome>(entity)
        .unwrap()
        .0
        .as_ref()
        .unwrap();
    assert_eq!(manifest.packages["npm"], ["typescript"]);
    assert_eq!(manifest.packages["homebrew-formula"], ["ripgrep"]);
    assert_eq!(manifest.packages["homebrew-cask"], ["ghostty"]);
    assert!(!legacy.exists());
    assert_eq!(
        fs::read_to_string(
            fixture
                .store
                .paths
                .config_dir
                .join("tools")
                .join("dotfiles/shell/.zshrc")
        )
        .unwrap(),
        "export VMUX=1\n"
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn requests_without_a_store_fail_instead_of_waiting_forever() {
    let mut fixture = Fixture::new();
    let read = fixture
        .app
        .world_mut()
        .spawn(ReadSpec {
            retain_lease: false,
        })
        .id();
    let write = fixture
        .app
        .world_mut()
        .spawn(WriteSpec {
            manifest: ToolsManifest::default(),
            retain_lease: false,
        })
        .id();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<ReadOutcome>(read)
            .unwrap()
            .0
            .is_err()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<WriteOutcome>(write)
            .unwrap()
            .0
            .is_err()
    );
    assert!(!fixture.store.paths.config_dir.join("tools").exists());
}

#[test]
fn conflicting_requests_cannot_overwrite_one_anothers_io() {
    let mut fixture = Fixture::new();
    let entity = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            ReadSpec {
                retain_lease: false,
            },
            WriteSpec {
                manifest: ToolsManifest::default(),
                retain_lease: false,
            },
        ))
        .id();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<ReadOutcome>(entity)
            .unwrap()
            .0
            .is_err()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<WriteOutcome>(entity)
            .unwrap()
            .0
            .is_err()
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
    assert!(!fixture.store.paths.config_dir.join("tools").exists());
}

#[test]
fn read_preserves_caller_retention_until_its_own_work_finishes() {
    let mut fixture = Fixture::new();
    let blocker = crate::Lease::try_from(&fixture.store.execution).unwrap();
    let entity = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            ReadSpec {
                retain_lease: false,
            },
            vmux_ecs::OperationRetained,
        ))
        .id();
    for _ in 0..3 {
        fixture.app.update();
    }
    assert!(fixture.app.world().get::<ReadOutcome>(entity).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::OperationRetained>(entity)
            .is_some()
    );
    drop(blocker);
    let deadline = Instant::now() + Duration::from_secs(3);
    while fixture.app.world().get::<ReadOutcome>(entity).is_none() {
        fixture.app.update();
        assert!(Instant::now() < deadline, "blocked read did not drain");
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        fixture
            .app
            .world()
            .get::<ReadOutcome>(entity)
            .unwrap()
            .0
            .is_ok()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::OperationRetained>(entity)
            .is_some()
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn ambiguous_legacy_layout_refuses_without_overwriting_either_directory() {
    let mut fixture = Fixture::new();
    let legacy = fixture.directory.path().join("registry");
    fs::create_dir_all(&legacy).unwrap();
    fs::create_dir_all(fixture.store.paths.config_dir.join("tools")).unwrap();
    fs::write(legacy.join("registry.toml"), "legacy").unwrap();
    fs::write(fixture.store.paths.config_dir.join("tools.ron"), "current").unwrap();
    let entity = fixture.read(false);
    assert!(
        fixture
            .app
            .world()
            .get::<ReadOutcome>(entity)
            .unwrap()
            .0
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(legacy.join("registry.toml")).unwrap(),
        "legacy"
    );
    assert_eq!(
        fs::read_to_string(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        "current"
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn retained_lease_serializes_read_write_and_preserves_foreign_brewfile_lines() {
    let mut fixture = Fixture::new();
    fs::create_dir_all(fixture.store.paths.config_dir.join("tools")).unwrap();
    let path = fixture.store.paths.config_dir.join("tools/Brewfile");
    fs::write(&path, "tap \"homebrew/cask-fonts\"\n# keep this\nbrew \"fd\", link: false\nbrew \"old\"\nmas \"Xcode\", id: 497799835\n").unwrap();
    let entity = fixture.read(true);
    assert!(crate::Lease::try_from(&fixture.store.execution).is_err());
    let mut manifest = fixture
        .app
        .world()
        .get::<ReadOutcome>(entity)
        .unwrap()
        .0
        .as_ref()
        .unwrap()
        .clone();
    manifest.packages.insert(
        "homebrew-formula".into(),
        vec!["fd".into(), "ripgrep".into()],
    );
    manifest
        .packages
        .insert("homebrew-cask".into(), vec!["ghostty".into()]);
    fixture.write(entity, manifest);
    assert!(
        fixture
            .app
            .world()
            .get::<WriteOutcome>(entity)
            .unwrap()
            .0
            .is_ok()
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "tap \"homebrew/cask-fonts\"\n# keep this\nbrew \"fd\", link: false\nmas \"Xcode\", id: 497799835\nbrew \"ripgrep\"\ncask \"ghostty\"\n"
    );
    assert!(crate::Lease::try_from(&fixture.store.execution).is_err());
    fixture
        .app
        .world_mut()
        .entity_mut(entity)
        .remove::<StoreLease>();
    assert!(crate::Lease::try_from(&fixture.store.execution).is_ok());
    let fresh = fixture.read(false);
    let persisted = fixture
        .app
        .world()
        .get::<ReadOutcome>(fresh)
        .unwrap()
        .0
        .as_ref()
        .unwrap();
    assert_eq!(persisted.packages["homebrew-formula"], ["fd", "ripgrep"]);
    assert_eq!(persisted.packages["homebrew-cask"], ["ghostty"]);
    assert_eq!(persisted.packages.len(), 2);
}
