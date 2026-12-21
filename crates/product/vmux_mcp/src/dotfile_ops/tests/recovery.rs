use std::time::{Duration, Instant};

use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{Operation, OperationState};
use vmux_job::JobRequest;

use super::super::*;
use super::Fixture;
use crate::dotfiles::{
    DisableDotfilePackage, DisabledDotfilePackage, DiscoverDotfilePackages,
    DiscoveredDotfilePackages, DotfilePlan, LinkDotfilePackage, LinkedDotfilePackage,
    PlanDotfilePackage,
};
use vmux_tool::io::CleanupPath;
use vmux_tool::{ToolOperationFailed, ToolStore, ToolStoreTarget};

#[test]
fn dotfile_changes_preserve_brewfile_bytes() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    let brewfile = vmux_tool::ToolStoreOps(&fixture.store).brewfile_path();
    let expected = b"# keep exact bytes\nbrew \"ripgrep\", link: false";
    std::fs::write(&brewfile, expected).unwrap();
    let mut manifest = vmux_tool::ToolsManifest::default();
    vmux_tool::ToolsManifestMut(&mut manifest).set_package("homebrew-formula", "ripgrep", true);
    vmux_tool::ToolsManifestOps(&manifest)
        .write_to(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
        .unwrap();
    let link = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.brewfile.link").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(link);
    assert!(
        fixture
            .app
            .world()
            .get::<LinkedDotfilePackage>(link)
            .is_some()
    );
    assert_eq!(std::fs::read(&brewfile).unwrap(), expected);
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.brewfile.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(disable);
    assert!(
        fixture
            .app
            .world()
            .get::<DisabledDotfilePackage>(disable)
            .is_some()
    );
    assert_eq!(std::fs::read(&brewfile).unwrap(), expected);
    assert!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
}

#[test]
fn disable_clears_a_package_replaced_by_an_ordinary_file() {
    let mut fixture = Fixture::new();
    std::fs::create_dir_all(vmux_tool::ToolStoreOps(&fixture.store).dotfiles_dir()).unwrap();
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("shell"),
        b"foreign root",
    )
    .unwrap();
    let mut manifest = vmux_tool::ToolsManifest::default();
    vmux_tool::ToolsManifestMut(&mut manifest).set_dotfile_package("shell", true);
    vmux_tool::ToolsManifestOps(&manifest)
        .write_to(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
        .unwrap();
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.file-root.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(disable);
    assert!(
        fixture
            .app
            .world()
            .get::<DisabledDotfilePackage>(disable)
            .is_some()
    );
    assert_eq!(
        std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .dotfiles_dir()
                .join("shell")
        )
        .unwrap(),
        b"foreign root"
    );
    assert!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn relative_store_paths_share_one_absolute_native_context() {
    let cwd = std::env::current_dir().unwrap();
    let directory = tempfile::tempdir_in(&cwd).unwrap();
    let relative = directory.path().strip_prefix(&cwd).unwrap();
    let store = ToolStore::new(relative.join("config"), relative.join("home"));
    let root = directory.path().join("config/tools/dotfiles/shell");
    let home = directory.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(root.join(".zshrc"), b"shell").unwrap();
    vmux_tool::ToolsManifestOps(&vmux_tool::ToolsManifest::default())
        .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
        .unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_tool::ToolRuntimePlugin,
        DotfileOperationsPlugin,
    ));
    let request = app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.relative.link").unwrap(),
            store.clone(),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<LinkedDotfilePackage>(request).is_none() {
        app.update();
        assert!(app.world().get::<ToolOperationFailed>(request).is_none());
        assert!(Instant::now() < deadline, "relative link did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(std::fs::read(home.join(".zshrc")).unwrap(), b"shell");
    assert_eq!(
        vmux_path::PathIdentity::resolve(home.join(".zshrc")),
        vmux_path::PathIdentity::resolve(root.join(".zshrc"))
    );
    assert!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&store).manifest_path())
            .unwrap()
            .dotfiles
            .packages
            .contains(&"shell".to_string())
    );
    assert!(vmux_tool::ToolStoreOps(&store).lease().is_some());
}

#[test]
fn linking_revalidates_previously_linked_targets_before_commit() {
    for foreign in [false, true] {
        let mut fixture = Fixture::new();
        let root = fixture.package("shell");
        let target = vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc");
        std::os::unix::fs::symlink(root.join(".zshrc"), &target).unwrap();
        let replacement = target.clone();
        fixture
            .app
            .add_observer(move |trigger: On<Add<Changing>>, files: Query<&Source>| {
                if files
                    .get(trigger.event_target())
                    .is_ok_and(|source| source.0.file_name().is_some_and(|name| name == "editor"))
                {
                    std::fs::remove_file(&replacement).unwrap();
                    if foreign {
                        std::fs::write(&replacement, b"foreign replacement").unwrap();
                    }
                }
            });
        let link = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.preflight.revalidation").unwrap(),
                ToolStoreTarget::new(fixture.source),
                LinkDotfilePackage::new("shell"),
            ))
            .id();
        fixture.finish(link);
        if foreign {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<ToolOperationFailed>(link)
                    .is_some()
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"foreign replacement");
            assert!(
                vmux_tool::ToolsManifest::read(
                    &vmux_tool::ToolStoreOps(&fixture.store).manifest_path()
                )
                .unwrap()
                .dotfiles
                .packages
                .is_empty()
            );
            assert!(
                vmux_tool::ToolStoreOps(&fixture.store)
                    .home()
                    .join(".config/editor")
                    .symlink_metadata()
                    .is_err()
            );
        } else {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<LinkedDotfilePackage>(link)
                    .is_some()
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"shell");
            assert!(
                vmux_tool::ToolsManifest::read(
                    &vmux_tool::ToolStoreOps(&fixture.store).manifest_path()
                )
                .unwrap()
                .dotfiles
                .packages
                .contains(&"shell".to_string())
            );
        }
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn failed_manifest_publication_restores_links_without_another_configuration_write() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    let link = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.failed-save.setup").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(link);
    let manifest_path = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    let manifest = manifest_path.clone();
    fixture.app.add_observer(move |_: On<Add<Saving>>| {
        std::fs::remove_file(&manifest).unwrap();
        std::fs::create_dir(&manifest).unwrap();
    });
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.failed-save.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(disable);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(disable)
            .is_some()
    );
    assert!(manifest_path.is_dir());
    for path in [".zshrc", ".config/editor"] {
        assert_eq!(
            vmux_path::PathIdentity::resolve(
                vmux_tool::ToolStoreOps(&fixture.store).home().join(path)
            ),
            vmux_path::PathIdentity::resolve(root.join(path))
        );
    }
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn failed_rollback_retries_when_the_waiter_was_already_queued() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    let link = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.retry.setup").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(link);
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let manifest = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    let target = vmux_tool::ToolStoreOps(&fixture.store)
        .home()
        .join(".zshrc");
    let store = fixture.store.clone();
    let waiter = std::sync::Arc::new(std::sync::Mutex::new(None));
    let queued = waiter.clone();
    fixture
        .app
        .add_observer(move |_: On<Add<Saving>>, mut commands: Commands| {
            std::fs::remove_file(&manifest).unwrap();
            std::fs::create_dir(&manifest).unwrap();
            std::fs::write(&target, b"rollback obstruction").unwrap();
            let request = commands
                .spawn((
                    Operation::bundle("test.dotfile.retry.waiter").unwrap(),
                    store.clone(),
                    PlanDotfilePackage::new("shell"),
                ))
                .id();
            *queued.lock().unwrap() = Some(request);
        });
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.retry.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture
        .app
        .world()
        .get::<ToolOperationFailed>(disable)
        .is_none()
    {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "rollback did not report its obstruction"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let queued = waiter.lock().unwrap().unwrap();
    assert!(fixture.app.world().get::<DotfilePlan>(queued).is_none());
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    std::fs::remove_file(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc"),
    )
    .unwrap();
    std::fs::remove_dir(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store).manifest_path(),
        before,
    )
    .unwrap();
    fixture.finish(disable);
    fixture.finish(queued);
    let plan = fixture.app.world().get::<DotfilePlan>(queued).unwrap();
    assert_eq!(
        (
            plan.links
                .iter()
                .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Linked)
                .count(),
            plan.links
                .iter()
                .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Missing)
                .count(),
            plan.links
                .iter()
                .filter(|link| link.state == crate::dotfiles::DotfileLinkState::Conflict)
                .count(),
        ),
        (2, 0, 0)
    );
    for path in [".zshrc", ".config/editor"] {
        assert_eq!(
            vmux_path::PathIdentity::resolve(
                vmux_tool::ToolStoreOps(&fixture.store).home().join(path)
            ),
            vmux_path::PathIdentity::resolve(root.join(path))
        );
    }
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn queued_path_cleanup_survives_cancellation_and_suppressed_native_results() {
    for suppress in [false, true] {
        let mut fixture = Fixture::new();
        let root = fixture.package("shell");
        let link = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.cleanup.setup").unwrap(),
                ToolStoreTarget::new(fixture.source),
                LinkDotfilePackage::new("shell"),
            ))
            .id();
        fixture.finish(link);
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let sentinel = vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join("unrelated");
        std::fs::write(&sentinel, b"foreign content").unwrap();
        fixture.app.insert_resource(vmux_job::BlockingRuntime::new(
            vmux_job::blocking::BlockingPool::new("cleanup-pressure", 1, 8),
            vmux_job::blocking::BlockingPool::new("unused", 0, 0),
            vmux_job::blocking::BlockingPool::new("unused", 0, 0),
        ));
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let receiver = std::sync::Mutex::new(Some(release_rx));
        let held = std::sync::Arc::new(std::sync::Mutex::new(None));
        let captured = held.clone();
        fixture.app.add_observer(
            move |_: On<Add<JobRequest<CleanupPath>>>, runtime: Res<vmux_job::BlockingRuntime>| {
                let Some(receiver) = receiver.lock().unwrap().take() else {
                    return;
                };
                let started = started_tx.clone();
                *captured.lock().unwrap() = Some(
                    vmux_job::BlockingRuntimeOps(&runtime)
                        .spawn(None, move || {
                            started.send(()).unwrap();
                            receiver.recv_timeout(Duration::from_secs(10)).unwrap();
                        })
                        .unwrap(),
                );
            },
        );
        let disable = fixture
            .app
            .world_mut()
            .spawn((
                fixture.store.clone(),
                CliInvocation {
                    command: "tool.unlink".into(),
                    arguments: std::collections::BTreeMap::from([(
                        "package".into(),
                        vec![std::ffi::OsString::from("shell")],
                    )]),
                },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        let file = loop {
            fixture.app.update();
            let found = fixture
                .app
                .world_mut()
                .query_filtered::<(Entity, &ForwardReceipt), With<CleaningPaths>>()
                .iter(fixture.app.world())
                .find(|(_, receipt)| vmux_tool::io::PathReceiptOps(&receipt.0).pending())
                .map(|(entity, _)| entity);
            if let Some(file) = found {
                break file;
            }
            assert!(Instant::now() < deadline, "native cleanup was not queued");
            std::thread::sleep(Duration::from_millis(1));
        };
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(disable)
            .insert(OperationState::Canceled);
        if suppress {
            fixture
                .app
                .world_mut()
                .entity_mut(file)
                .insert(OperationState::Canceled);
        }
        for _ in 0..3 {
            fixture.app.update();
        }
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
        assert!(fixture.app.world().get::<CliResult>(disable).is_none());
        release_tx.send(()).unwrap();
        fixture.finish(disable);
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before
        );
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"foreign content");
        for path in [".zshrc", ".config/editor"] {
            assert_eq!(
                vmux_path::PathIdentity::resolve(
                    vmux_tool::ToolStoreOps(&fixture.store).home().join(path)
                ),
                vmux_path::PathIdentity::resolve(root.join(path))
            );
        }
        for path in [
            vmux_tool::ToolStoreOps(&fixture.store).home().to_path_buf(),
            vmux_tool::ToolStoreOps(&fixture.store)
                .home()
                .join(".config"),
        ] {
            for entry in std::fs::read_dir(path).unwrap() {
                assert!(
                    !entry
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".vmux-link-")
                );
            }
        }
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
        drop(held);
    }
}

#[test]
fn published_configuration_failure_does_not_block_link_restoration() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    let link = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.config-recovery.setup").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(link);
    let before =
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap();
    fixture.app.add_observer(
        |trigger: On<Add<Saving>>, work: Query<&Work>, mut commands: Commands| {
            let owner = work.get(trigger.event_target()).unwrap();
            commands
                .entity(owner.requester)
                .insert(OperationState::Canceled);
        },
    );
    let manifest = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    fixture
        .app
        .add_observer(move |_: On<Add<ConfigPublished>>| {
            std::fs::remove_file(&manifest).unwrap();
            std::fs::create_dir(&manifest).unwrap();
        });
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.config-recovery.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        let restored = [".zshrc", ".config/editor"].iter().all(|path| {
            vmux_tool::ToolStoreOps(&fixture.store)
                .home()
                .join(path)
                .symlink_metadata()
                .is_ok()
        });
        if restored
            && fixture
                .app
                .world()
                .get::<ToolOperationFailed>(disable)
                .is_some()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "configuration failure blocked link restoration"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        vmux_tool::ToolStoreOps(&fixture.store)
            .manifest_path()
            .is_dir()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    for path in [".zshrc", ".config/editor"] {
        assert_eq!(
            vmux_path::PathIdentity::resolve(
                vmux_tool::ToolStoreOps(&fixture.store).home().join(path)
            ),
            vmux_path::PathIdentity::resolve(root.join(path))
        );
    }
    std::fs::remove_dir(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    fixture.finish(disable);
    assert_eq!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn discovery_distinguishes_a_missing_catalog_from_a_non_directory() {
    for occupied in [false, true] {
        let mut fixture = Fixture::new();
        if occupied {
            std::fs::create_dir_all(vmux_tool::ToolStoreOps(&fixture.store).root()).unwrap();
            std::fs::write(
                vmux_tool::ToolStoreOps(&fixture.store).dotfiles_dir(),
                b"foreign catalog",
            )
            .unwrap();
        }
        let request = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.catalog.type").unwrap(),
                ToolStoreTarget::new(fixture.source),
                DiscoverDotfilePackages,
            ))
            .id();
        fixture.finish(request);
        if occupied {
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
                    .get::<DiscoveredDotfilePackages>(request)
                    .is_none()
            );
            assert_eq!(
                std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).dotfiles_dir()).unwrap(),
                b"foreign catalog"
            );
        } else {
            assert!(
                fixture
                    .app
                    .world()
                    .get::<DiscoveredDotfilePackages>(request)
                    .unwrap()
                    .packages
                    .is_empty()
            );
            assert!(
                !vmux_tool::ToolStoreOps(&fixture.store)
                    .dotfiles_dir()
                    .exists()
            );
        }
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn discovery_materializes_only_valid_native_package_directories() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    fixture.package("editor");
    fixture.package(".hidden");
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("ordinary-file"),
        b"file",
    )
    .unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.discover").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DiscoverDotfilePackages,
        ))
        .id();
    fixture.finish(request);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<DiscoveredDotfilePackages>(request)
            .unwrap()
            .packages,
        ["editor", "shell"]
    );
}

#[test]
fn queued_planning_rejects_cancelled_replaced_and_deleted_requesters() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        fixture.package("shell");
        let blocker = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
        let request = fixture.plan("shell");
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
                        vmux_tool::ToolStoreOps(&fixture.store).home(),
                    ));
            }
            "requester" => {
                fixture.app.world_mut().despawn(request);
            }
            _ => unreachable!(),
        }
        drop(blocker);
        fixture.finish(request);
        assert!(
            fixture.app.world().get::<DotfilePlan>(request).is_none(),
            "{interruption}"
        );
        assert!(
            vmux_tool::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
    }
}
