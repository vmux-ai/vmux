use std::time::{Duration, Instant};

use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{Operation, OperationState};

use super::super::*;
use super::Fixture;
use crate::dotfiles::{
    AdoptDotfile, AdoptedDotfile, ApplyEnabledDotfiles, DisableDotfilePackage,
    DisabledDotfilePackage, DotfilePlan, ImportAvailableDotfiles, ImportedAvailableDotfiles,
    LinkDotfilePackage, LinkedDotfilePackage,
};
use vmux_tool::{ToolOperationFailed, ToolOperationSucceeded, ToolStore, ToolStoreTarget};

#[test]
fn adoption_moves_and_links_before_committing_configuration() {
    let mut fixture = Fixture::new();
    let source = vmux_tool::ToolStoreOps(&fixture.store)
        .home()
        .join(".adopt-qa");
    std::fs::write(&source, b"original content").unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.adoption").unwrap(),
            ToolStoreTarget::new(fixture.source),
            AdoptDotfile::new(&source, "shell"),
        ))
        .id();
    fixture.finish(request);
    let destination = vmux_tool::ToolStoreOps(&fixture.store)
        .dotfiles_dir()
        .join("shell/.adopt-qa");
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationSucceeded>(request)
            .is_some(),
        "adoption failed: {:?}",
        fixture.app.world().get::<ToolOperationFailed>(request)
    );
    assert_eq!(std::fs::read(&destination).unwrap(), b"original content");
    assert!(source.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&source).unwrap(), b"original content");
    assert_eq!(
        vmux_path::PathIdentity::resolve(
            &fixture
                .app
                .world()
                .get::<AdoptedDotfile>(request)
                .unwrap()
                .path
        ),
        vmux_path::PathIdentity::resolve(&destination)
    );
    assert_eq!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .dotfiles
            .packages,
        ["shell"]
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn adoption_cancellation_after_move_restores_the_original_file_and_configuration() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        let source = vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".adopt-qa");
        std::fs::write(&source, b"original content").unwrap();
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let destination = vmux_tool::ToolStoreOps(&fixture.store)
            .dotfiles_dir()
            .join("shell/.adopt-qa");
        let request = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.adoption.cancel").unwrap(),
                ToolStoreTarget::new(fixture.source),
                AdoptDotfile::new(&source, "shell"),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !destination.is_file() {
            fixture.app.update();
            assert!(Instant::now() < deadline, "adopt file was not moved");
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
            std::fs::read(&source).unwrap(),
            b"original content",
            "{interruption}"
        );
        assert!(source.symlink_metadata().unwrap().is_file());
        assert!(!destination.exists());
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before
        );
        assert!(fixture.app.world().get::<AdoptedDotfile>(request).is_none());
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn adoption_restores_the_file_while_published_configuration_recovery_is_blocked() {
    let mut fixture = Fixture::new();
    let source = vmux_tool::ToolStoreOps(&fixture.store)
        .home()
        .join(".adopt-qa");
    let destination = vmux_tool::ToolStoreOps(&fixture.store)
        .dotfiles_dir()
        .join("shell/.adopt-qa");
    let manifest = vmux_tool::ToolStoreOps(&fixture.store).manifest_path();
    std::fs::write(&source, b"original content").unwrap();
    let before = vmux_tool::ToolsManifest::read(&manifest).unwrap();
    fixture.app.add_observer(
        |trigger: On<Add<Saving>>, work: Query<&Work>, mut commands: Commands| {
            let owner = work.get(trigger.event_target()).unwrap();
            commands
                .entity(owner.requester)
                .insert(OperationState::Canceled);
        },
    );
    let blocked = manifest.clone();
    fixture
        .app
        .add_observer(move |_: On<Add<ConfigPublished>>| {
            std::fs::remove_file(&blocked).unwrap();
            std::fs::create_dir(&blocked).unwrap();
        });
    let request = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            CliInvocation {
                command: "tool.adopt".into(),
                arguments: std::collections::BTreeMap::from([
                    ("path".into(), vec![source.clone().into_os_string()]),
                    ("package".into(), vec!["shell".into()]),
                ]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if manifest.is_dir()
            && source.symlink_metadata().is_ok_and(|entry| entry.is_file())
            && !destination.exists()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "configuration failure blocked adopted-file restoration"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(std::fs::read(&source).unwrap(), b"original content");
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    assert!(fixture.app.world().get::<CliResult>(request).is_none());
    std::fs::remove_dir(&manifest).unwrap();
    fixture.finish(request);
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture.app.world().get::<CliResult>(request).is_none() {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "adoption CLI did not return after recovery"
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
    assert_eq!(vmux_tool::ToolsManifest::read(&manifest).unwrap(), before);
    assert!(fixture.app.world().get::<AdoptedDotfile>(request).is_none());
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn adoption_refuses_an_occupied_destination_without_replacing_either_file() {
    let mut fixture = Fixture::new();
    let source = vmux_tool::ToolStoreOps(&fixture.store)
        .home()
        .join(".adopt-qa");
    let destination = vmux_tool::ToolStoreOps(&fixture.store)
        .dotfiles_dir()
        .join("shell/.adopt-qa");
    std::fs::write(&source, b"original").unwrap();
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
    std::fs::write(&destination, b"foreign").unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.adoption.refusal").unwrap(),
            ToolStoreTarget::new(fixture.source),
            AdoptDotfile::new(&source, "shell"),
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert_eq!(std::fs::read(source).unwrap(), b"original");
    assert_eq!(std::fs::read(destination).unwrap(), b"foreign");
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn available_import_commits_selected_packages_and_is_idempotent() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    fixture.package("editor");
    fixture.package(".hidden");
    let mut manifest = vmux_tool::ToolsManifest::default();
    vmux_tool::ToolsManifestMut(&mut manifest).set_dotfile_package("shell", true);
    vmux_tool::ToolsManifestMut(&mut manifest).set_package("npm", "preserved", true);
    vmux_tool::ToolsManifestOps(&manifest)
        .write_to(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
        .unwrap();
    for expected in [1, 0] {
        let request = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.available.import").unwrap(),
                ToolStoreTarget::new(fixture.source),
                ImportAvailableDotfiles,
            ))
            .id();
        fixture.finish(request);
        assert_eq!(
            fixture
                .app
                .world()
                .get::<ImportedAvailableDotfiles>(request)
                .unwrap()
                .packages,
            expected
        );
        let saved = vmux_tool::ToolsManifest::read(
            &vmux_tool::ToolStoreOps(&fixture.store).manifest_path(),
        )
        .unwrap();
        assert_eq!(saved.dotfiles.packages, ["editor", "shell"]);
        assert_eq!(saved.packages["npm"], ["preserved"]);
        assert_eq!(
            std::fs::read(
                vmux_tool::ToolStoreOps(&fixture.store)
                    .dotfiles_dir()
                    .join("editor/.zshrc")
            )
            .unwrap(),
            b"shell"
        );
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn queued_available_import_refuses_retired_owners_without_changing_configuration() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        fixture.package("shell");
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let blocker = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
        let request = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.available.refusal").unwrap(),
                ToolStoreTarget::new(fixture.source),
                ImportAvailableDotfiles,
            ))
            .id();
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
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ImportedAvailableDotfiles>(request)
                .is_none()
        );
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    }
}

#[test]
fn link_and_disable_commit_only_after_native_links_complete() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    let link = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.link").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(link);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LinkedDotfilePackage>(link)
            .unwrap()
            .files,
        2
    );
    let manifest =
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap();
    assert_eq!(manifest.dotfiles.packages, ["shell"]);
    for relative in [".zshrc", ".config/editor"] {
        let target = vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(relative);
        let path = std::fs::read_link(&target).unwrap();
        assert!(!path.is_absolute());
        assert_eq!(
            vmux_path::PathIdentity::resolve(&target),
            vmux_path::PathIdentity::resolve(root.join(relative))
        );
    }
    let disable = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.disable").unwrap(),
            ToolStoreTarget::new(fixture.source),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(disable);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<DisabledDotfilePackage>(disable)
            .unwrap()
            .files,
        2
    );
    assert!(
        vmux_tool::ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
    assert!(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc")
            .symlink_metadata()
            .is_err()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn interrupted_linking_rolls_back_owned_paths_before_releasing_the_store() {
    for interruption in ["cancel", "store", "requester", "foreign"] {
        let mut fixture = Fixture::new();
        fixture.package("shell");
        let before =
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
        let request = fixture
            .app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.interrupted.link").unwrap(),
                ToolStoreTarget::new(fixture.source),
                LinkDotfilePackage::new("shell"),
            ))
            .id();
        let target = vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".config/editor");
        let deadline = Instant::now() + Duration::from_secs(5);
        while target.symlink_metadata().is_err() {
            fixture.app.update();
            assert!(Instant::now() < deadline, "link was not created");
            std::thread::sleep(Duration::from_millis(1));
        }
        if interruption == "foreign" {
            std::fs::remove_file(&target).unwrap();
            std::fs::write(&target, b"foreign replacement").unwrap();
        }
        match interruption {
            "cancel" | "foreign" => {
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
        for relative in [".config/editor", ".zshrc"] {
            if interruption == "foreign" && relative == ".config/editor" {
                assert_eq!(std::fs::read(&target).unwrap(), b"foreign replacement");
                continue;
            }
            assert!(
                vmux_tool::ToolStoreOps(&fixture.store)
                    .home()
                    .join(relative)
                    .symlink_metadata()
                    .is_err(),
                "{interruption}: {relative} survived rollback"
            );
        }
        assert_eq!(
            std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
            before,
            "{interruption}"
        );
        assert!(
            vmux_tool::ToolStoreOps(&fixture.store).lease().is_some(),
            "{interruption}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<LinkedDotfilePackage>(request)
                .is_none(),
            "{interruption}"
        );
    }
}

#[test]
fn conflicting_link_plans_preserve_configuration_and_foreign_targets() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc"),
        b"foreign",
    )
    .unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.conflict").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert_eq!(
        std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .home()
                .join(".zshrc")
        )
        .unwrap(),
        b"foreign"
    );
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".config/editor")
            .symlink_metadata()
            .is_err()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn planning_observes_the_native_tree_and_refuses_foreign_link_authority() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    std::fs::create_dir_all(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".config"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        root.join(".zshrc"),
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc"),
    )
    .unwrap();
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".config/editor"),
        b"foreign",
    )
    .unwrap();
    std::fs::write(root.join("missing"), b"missing").unwrap();
    std::os::unix::fs::symlink(
        fixture.directory.path().join("outside"),
        root.join("ignored-link"),
    )
    .unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture.plan("shell");
    fixture.finish(request);
    let plan = fixture.app.world().get::<DotfilePlan>(request).unwrap();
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
        (1, 1, 1)
    );
    assert_eq!(plan.links.len(), 3);
    assert_eq!(
        std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .home()
                .join(".config/editor")
        )
        .unwrap(),
        b"foreign"
    );
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn enabled_packages_are_all_preflighted_before_any_link_is_created() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    fixture.package("editor");
    std::fs::write(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".zshrc"),
        b"foreign",
    )
    .unwrap();
    let mut manifest = vmux_tool::ToolsManifest::default();
    vmux_tool::ToolsManifestMut(&mut manifest).set_dotfile_package("shell", true);
    vmux_tool::ToolsManifestMut(&mut manifest).set_dotfile_package("editor", true);
    vmux_tool::ToolsManifestOps(&manifest)
        .write_to(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
        .unwrap();
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("test.dotfile.apply.enabled").unwrap(),
            ToolStoreTarget::new(fixture.source),
            ApplyEnabledDotfiles,
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<ToolOperationFailed>(request)
            .is_some()
    );
    assert!(
        vmux_tool::ToolStoreOps(&fixture.store)
            .home()
            .join(".config/editor")
            .symlink_metadata()
            .is_err()
    );
    assert_eq!(
        std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .home()
                .join(".zshrc")
        )
        .unwrap(),
        b"foreign"
    );
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn overridden_data_root_keeps_configuration_and_link_effects_in_the_copy() {
    if let Some(root) = std::env::var_os("VMUX_QA_PATHS_CHILD") {
        let root = std::path::PathBuf::from(root);
        let store = ToolStore::current();
        assert!(
            vmux_tool::ToolStoreOps(&store).root().starts_with(&root),
            "refuse live configuration writes"
        );
        assert!(
            vmux_tool::ToolStoreOps(&store).home().starts_with(&root),
            "refuse live home mutations"
        );
        vmux_tool::ToolsManifestOps(&vmux_tool::ToolsManifest::default())
            .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
            .unwrap();
        let source = vmux_tool::ToolStoreOps(&store)
            .dotfiles_dir()
            .join("qa/.vmx-qa");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, b"copied input").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_tool::ToolRuntimePlugin,
            crate::dotfiles::DotfileToolPlugin,
        ));
        let owner = app.world_mut().spawn(store.clone()).id();
        let request = app
            .world_mut()
            .spawn((
                Operation::bundle("test.copied.dotfile.link").unwrap(),
                ToolStoreTarget::new(owner),
                LinkDotfilePackage::new("qa"),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app
            .world()
            .get::<vmux_tool::ToolOperationFinished>(request)
            .is_none()
        {
            app.update();
            assert!(Instant::now() < deadline, "copied operation did not drain");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<ToolOperationSucceeded>(request).is_some());
        assert!(vmux_tool::ToolStoreOps(&store).lease().is_some());
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let live = vmux_tool::ToolStoreOps(&ToolStore::current()).manifest_path();
    let before = std::fs::read(&live).ok();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dotfile_ops::tests::adoption::overridden_data_root_keeps_configuration_and_link_effects_in_the_copy",
            "--nocapture",
        ])
        .env("VMUX_DATA_DIR", directory.path())
        .env("VMUX_PROFILE", "qa")
        .env("VMUX_QA_PATHS_CHILD", directory.path())
        .env_remove("VMUX_TEST")
        .status()
        .unwrap();
    assert!(status.success());
    let config = directory.path().join("config/tools.ron");
    let manifest = vmux_tool::ToolsManifest::read(&config).unwrap();
    assert_eq!(manifest.dotfiles.packages, ["qa"]);
    assert_eq!(
        std::fs::read(directory.path().join("profiles/qa/home/.vmx-qa")).unwrap(),
        b"copied input"
    );
    assert_eq!(std::fs::read(&live).ok(), before);
}
