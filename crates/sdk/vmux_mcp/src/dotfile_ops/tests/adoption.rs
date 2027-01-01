use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::mem;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_ecs::{OperationBundle, OperationState};

use super::super::*;
use super::Fixture;
use crate::dotfiles::{
    AdoptDotfile, AdoptedDotfile, ApplyEnabledDotfiles, DisableDotfilePackage,
    DisabledDotfilePackage, DotfilePlan, ImportAvailableDotfiles, ImportedAvailableDotfiles,
    LinkDotfilePackage, LinkedDotfilePackage,
};
use vmux_tool::{OperationFailed, OperationSucceeded, Store, ToolStoreTarget};

#[test]
fn adoption_moves_and_links_before_committing_configuration() {
    let mut fixture = Fixture::new();
    let source = fixture.store.paths.home.join(".adopt-qa");
    fs::write(&source, b"original content").unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.dotfile.adoption").unwrap(),
            ToolStoreTarget::new(fixture.source),
            AdoptDotfile::new(&source, "shell"),
        ))
        .id();
    fixture.finish(request);
    let destination = fixture
        .store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("shell/.adopt-qa");
    assert!(
        fixture
            .app
            .world()
            .get::<OperationSucceeded>(request)
            .is_some(),
        "adoption failed: {:?}",
        fixture.app.world().get::<OperationFailed>(request)
    );
    assert_eq!(fs::read(&destination).unwrap(), b"original content");
    assert!(source.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(fs::read(&source).unwrap(), b"original content");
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
        vmux_tool::ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
            .unwrap()
            .dotfiles
            .packages,
        ["shell"]
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn adoption_cancellation_after_move_restores_the_original_file_and_configuration() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        let source = fixture.store.paths.home.join(".adopt-qa");
        fs::write(&source, b"original content").unwrap();
        let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
        let destination = fixture
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("shell/.adopt-qa");
        let request = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.dotfile.adoption.cancel").unwrap(),
                ToolStoreTarget::new(fixture.source),
                AdoptDotfile::new(&source, "shell"),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !destination.is_file() {
            fixture.app.update();
            assert!(Instant::now() < deadline, "adopt file was not moved");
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
            fs::read(&source).unwrap(),
            b"original content",
            "{interruption}"
        );
        assert!(source.symlink_metadata().unwrap().is_file());
        assert!(!destination.exists());
        assert_eq!(
            fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            before
        );
        assert!(fixture.app.world().get::<AdoptedDotfile>(request).is_none());
        assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
    }
}

#[test]
fn adoption_restores_the_file_while_published_configuration_recovery_is_blocked() {
    let mut fixture = Fixture::new();
    let source = fixture.store.paths.home.join(".adopt-qa");
    let destination = fixture
        .store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("shell/.adopt-qa");
    let manifest = fixture.store.paths.config_dir.join("tools.ron");
    fs::write(&source, b"original content").unwrap();
    let before = vmux_tool::ToolsManifest::try_from(&manifest).unwrap();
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
            fs::remove_file(&blocked).unwrap();
            fs::create_dir(&blocked).unwrap();
        });
    let request = fixture
        .app
        .world_mut()
        .spawn((
            fixture.store.clone(),
            CliInvocation {
                command: "tool.adopt".into(),
                arguments: BTreeMap::from([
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
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(fs::read(&source).unwrap(), b"original content");
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_err());
    assert!(fixture.app.world().get::<CliOutcome>(request).is_none());
    fs::remove_dir(&manifest).unwrap();
    fixture.finish(request);
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture.app.world().get::<CliOutcome>(request).is_none() {
        fixture.app.update();
        assert!(
            Instant::now() < deadline,
            "adoption CLI did not return after recovery"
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
    assert_eq!(
        vmux_tool::ToolsManifest::try_from(&manifest).unwrap(),
        before
    );
    assert!(fixture.app.world().get::<AdoptedDotfile>(request).is_none());
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn adoption_refuses_an_occupied_destination_without_replacing_either_file() {
    let mut fixture = Fixture::new();
    let source = fixture.store.paths.home.join(".adopt-qa");
    let destination = fixture
        .store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("shell/.adopt-qa");
    fs::write(&source, b"original").unwrap();
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::write(&destination, b"foreign").unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.dotfile.adoption.refusal").unwrap(),
            ToolStoreTarget::new(fixture.source),
            AdoptDotfile::new(&source, "shell"),
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert_eq!(fs::read(source).unwrap(), b"original");
    assert_eq!(fs::read(destination).unwrap(), b"foreign");
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn available_import_commits_selected_packages_and_is_idempotent() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    fixture.package("editor");
    fixture.package(".hidden");
    let mut manifest = vmux_tool::ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "npm", "preserved", true));
    <()>::try_from(vmux_tool::ManifestWrite(&fixture.store.paths, &manifest)).unwrap();
    for expected in [1, 0] {
        let request = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.dotfile.available.import").unwrap(),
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
        let saved =
            vmux_tool::ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
                .unwrap();
        assert_eq!(saved.dotfiles.packages, ["editor", "shell"]);
        assert_eq!(saved.packages["npm"], ["preserved"]);
        assert_eq!(
            fs::read(
                fixture
                    .store
                    .paths
                    .config_dir
                    .join("tools/dotfiles")
                    .join("editor/.zshrc")
            )
            .unwrap(),
            b"shell"
        );
        assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
    }
}

#[test]
fn queued_available_import_refuses_retired_owners_without_changing_configuration() {
    for interruption in ["cancel", "store", "requester"] {
        let mut fixture = Fixture::new();
        fixture.package("shell");
        let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
        let blocker = vmux_tool::Lease::try_from(&fixture.store.execution).unwrap();
        let request = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.dotfile.available.refusal").unwrap(),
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
        drop(blocker);
        fixture.finish(request);
        assert_eq!(
            fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            before
        );
        assert!(
            fixture
                .app
                .world()
                .get::<ImportedAvailableDotfiles>(request)
                .is_none()
        );
        assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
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
            OperationBundle::try_new("test.dotfile.link").unwrap(),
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
        vmux_tool::ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
            .unwrap();
    assert_eq!(manifest.dotfiles.packages, ["shell"]);
    for relative in [".zshrc", ".config/editor"] {
        let target = fixture.store.paths.home.join(relative);
        let path = fs::read_link(&target).unwrap();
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
            OperationBundle::try_new("test.dotfile.disable").unwrap(),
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
        vmux_tool::ToolsManifest::try_from(&fixture.store.paths.config_dir.join("tools.ron"))
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
    assert!(
        fixture
            .store
            .paths
            .home
            .join(".zshrc")
            .symlink_metadata()
            .is_err()
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn interrupted_linking_rolls_back_owned_paths_before_releasing_the_store() {
    for interruption in ["cancel", "store", "requester", "foreign"] {
        let mut fixture = Fixture::new();
        fixture.package("shell");
        let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
        let request = fixture
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.dotfile.interrupted.link").unwrap(),
                ToolStoreTarget::new(fixture.source),
                LinkDotfilePackage::new("shell"),
            ))
            .id();
        let target = fixture.store.paths.home.join(".config/editor");
        let deadline = Instant::now() + Duration::from_secs(5);
        while target.symlink_metadata().is_err() {
            fixture.app.update();
            assert!(Instant::now() < deadline, "link was not created");
            thread::sleep(Duration::from_millis(1));
        }
        if interruption == "foreign" {
            fs::remove_file(&target).unwrap();
            fs::write(&target, b"foreign replacement").unwrap();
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
        for relative in [".config/editor", ".zshrc"] {
            if interruption == "foreign" && relative == ".config/editor" {
                assert_eq!(fs::read(&target).unwrap(), b"foreign replacement");
                continue;
            }
            assert!(
                fixture
                    .store
                    .paths
                    .home
                    .join(relative)
                    .symlink_metadata()
                    .is_err(),
                "{interruption}: {relative} survived rollback"
            );
        }
        assert_eq!(
            fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
            before,
            "{interruption}"
        );
        assert!(
            vmux_tool::Lease::try_from(&fixture.store.execution).is_ok(),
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
    fs::write(fixture.store.paths.home.join(".zshrc"), b"foreign").unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.dotfile.conflict").unwrap(),
            ToolStoreTarget::new(fixture.source),
            LinkDotfilePackage::new("shell"),
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert_eq!(
        fs::read(fixture.store.paths.home.join(".zshrc")).unwrap(),
        b"foreign"
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(
        fixture
            .store
            .paths
            .home
            .join(".config/editor")
            .symlink_metadata()
            .is_err()
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn planning_observes_the_native_tree_and_refuses_foreign_link_authority() {
    let mut fixture = Fixture::new();
    let root = fixture.package("shell");
    fs::create_dir_all(fixture.store.paths.home.join(".config")).unwrap();
    symlink(root.join(".zshrc"), fixture.store.paths.home.join(".zshrc")).unwrap();
    fs::write(fixture.store.paths.home.join(".config/editor"), b"foreign").unwrap();
    fs::write(root.join("missing"), b"missing").unwrap();
    symlink(
        fixture.directory.path().join("outside"),
        root.join("ignored-link"),
    )
    .unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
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
        fs::read(fixture.store.paths.home.join(".config/editor")).unwrap(),
        b"foreign"
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn enabled_packages_are_all_preflighted_before_any_link_is_created() {
    let mut fixture = Fixture::new();
    fixture.package("shell");
    fixture.package("editor");
    fs::write(fixture.store.paths.home.join(".zshrc"), b"foreign").unwrap();
    let mut manifest = vmux_tool::ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "editor", true));
    <()>::try_from(vmux_tool::ManifestWrite(&fixture.store.paths, &manifest)).unwrap();
    let before = fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap();
    let request = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.dotfile.apply.enabled").unwrap(),
            ToolStoreTarget::new(fixture.source),
            ApplyEnabledDotfiles,
        ))
        .id();
    fixture.finish(request);
    assert!(
        fixture
            .app
            .world()
            .get::<OperationFailed>(request)
            .is_some()
    );
    assert!(
        fixture
            .store
            .paths
            .home
            .join(".config/editor")
            .symlink_metadata()
            .is_err()
    );
    assert_eq!(
        fs::read(fixture.store.paths.home.join(".zshrc")).unwrap(),
        b"foreign"
    );
    assert_eq!(
        fs::read(fixture.store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&fixture.store.execution).is_ok());
}

#[test]
fn overridden_data_root_keeps_configuration_and_link_effects_in_the_copy() {
    if let Some(root) = env::var_os("VMUX_QA_PATHS_CHILD") {
        let root = PathBuf::from(root);
        let store = Store::default();
        assert!(
            store.paths.config_dir.join("tools").starts_with(&root),
            "refuse live configuration writes"
        );
        assert!(
            store.paths.home.starts_with(&root),
            "refuse live home mutations"
        );
        <()>::try_from(vmux_tool::ManifestWrite(
            &store.paths,
            &vmux_tool::ToolsManifest::default(),
        ))
        .unwrap();
        let source = store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join("qa/.vmx-qa");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, b"copied input").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            vmux_tool::ToolRuntimePlugin,
            crate::dotfiles::DotfileToolPlugin,
        ));
        let owner = app.world_mut().spawn(store.clone()).id();
        let request = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.copied.dotfile.link").unwrap(),
                ToolStoreTarget::new(owner),
                LinkDotfilePackage::new("qa"),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app
            .world()
            .get::<vmux_tool::OperationFinished>(request)
            .is_none()
        {
            app.update();
            assert!(Instant::now() < deadline, "copied operation did not drain");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<OperationSucceeded>(request).is_some());
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let live = Store::default().paths.config_dir.join("tools.ron");
    let before = fs::read(&live).ok();
    let status = Command::new(env::current_exe().unwrap())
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
    let manifest = vmux_tool::ToolsManifest::try_from(&config).unwrap();
    assert_eq!(manifest.dotfiles.packages, ["qa"]);
    assert_eq!(
        fs::read(directory.path().join("profiles/qa/home/.vmx-qa")).unwrap(),
        b"copied input"
    );
    assert_eq!(fs::read(&live).ok(), before);
}
