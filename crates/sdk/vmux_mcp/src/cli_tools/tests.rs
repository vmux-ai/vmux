use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::mem;
use std::os::unix::fs::symlink;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::OperationState;

use super::*;
use crate::dotfiles::{DisableDotfilePackage, DisabledDotfilePackage};

#[test]
fn cli_adoption_uses_the_selected_home_and_commits_after_linking() {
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
    fs::create_dir_all(&store.paths.home).unwrap();
    let source = store.paths.home.join(".adopt-qa");
    fs::write(&source, b"original").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    let request = app
        .world_mut()
        .spawn((
            store.clone(),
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
    while app.world().get::<CliOutcome>(request).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "CLI adoption did not drain");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert!(source.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(fs::read(&source).unwrap(), b"original");
    assert_eq!(
        fs::read(
            store
                .paths
                .config_dir
                .join("tools/dotfiles")
                .join("shell/.adopt-qa")
        )
        .unwrap(),
        b"original"
    );
    assert_eq!(
        ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron"))
            .unwrap()
            .dotfiles
            .packages,
        ["shell"]
    );
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
}

#[test]
fn cli_available_import_uses_the_selected_store_and_preserves_other_packages() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "npm", "preserved", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
    let package = store.paths.config_dir.join("tools/dotfiles").join("shell");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join(".zshrc"), b"shell").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    let request = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.import.dotfiles".into(),
                arguments: BTreeMap::new(),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(request).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "available import did not drain");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    let saved = ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron")).unwrap();
    assert_eq!(saved.dotfiles.packages, ["shell"]);
    assert_eq!(saved.packages["npm"], ["preserved"]);
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
}

#[test]
fn cli_physical_import_uses_the_selected_store_and_refuses_duplicate_packages() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "npm", "preserved", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
    let input = directory.path().join("input");
    fs::create_dir_all(input.join("shell")).unwrap();
    fs::write(input.join("shell/.zshrc"), b"shell").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    for duplicate in [false, true] {
        let request = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: "tool.import.dotfiles".into(),
                    arguments: BTreeMap::from([("path".into(), vec![OsString::from(&input)])]),
                },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.world().get::<CliOutcome>(request).is_none() {
            app.update();
            assert!(
                Instant::now() < deadline,
                "physical CLI import did not drain"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            app.world().get::<CliOutcome>(request).unwrap().0.is_err(),
            duplicate
        );
        assert_eq!(
            fs::read(
                store
                    .paths
                    .config_dir
                    .join("tools/dotfiles")
                    .join("shell/.zshrc")
            )
            .unwrap(),
            b"shell"
        );
        let saved = ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron")).unwrap();
        assert_eq!(saved.dotfiles.packages, ["shell"]);
        assert_eq!(saved.packages["npm"], ["preserved"]);
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
        app.world_mut().despawn(request);
    }
}

#[test]
fn cli_apply_and_unlink_share_dotfile_operations_for_the_selected_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
    let source = store
        .paths
        .config_dir
        .join("tools/dotfiles")
        .join("shell/.zshrc");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"shell").unwrap();
    let target = store.paths.home.join(".zshrc");
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    for command in ["tool.apply", "tool.unlink"] {
        let request = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: command.into(),
                    arguments: BTreeMap::from([("package".into(), vec!["shell".into()])]),
                },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.world().get::<CliOutcome>(request).is_none() {
            app.update();
            assert!(Instant::now() < deadline, "{command} did not drain");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
        if command == "tool.apply" {
            assert_eq!(fs::read(&target).unwrap(), b"shell");
            assert_eq!(
                vmux_path::PathIdentity::resolve(&target),
                vmux_path::PathIdentity::resolve(&source)
            );
        } else {
            assert!(target.symlink_metadata().is_err());
            assert!(
                ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron"))
                    .unwrap()
                    .dotfiles
                    .packages
                    .is_empty()
            );
        }
        assert!(
            vmux_tool::Lease::try_from(&store.execution).is_ok(),
            "{command}"
        );
        app.world_mut().despawn(request);
    }
}

#[test]
fn cli_status_uses_canonical_dotfile_plans_for_the_selected_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "missing", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
    let package = store.paths.config_dir.join("tools/dotfiles").join("shell");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join(".zshrc"), b"shell").unwrap();
    let before = fs::read(store.paths.config_dir.join("tools.ron")).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    let request = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.status".into(),
                arguments: BTreeMap::new(),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(request).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "CLI status did not complete");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert_eq!(
        fs::read(store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    assert!(
        app.world_mut()
            .query_filtered::<Entity, With<StatusPlan>>()
            .iter(app.world())
            .next()
            .is_none()
    );
}

#[test]
fn cli_status_cancellation_and_store_replacement_drain_owned_plans() {
    for interruption in ["cancel", "store"] {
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
        let package = store.paths.config_dir.join("tools/dotfiles").join("shell");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join(".zshrc"), b"shell").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_manifest::RegistryPlugin,
            vmux_job::JobsPlugin,
            ToolCliPlugin,
        ));
        let request = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: "tool.status".into(),
                    arguments: BTreeMap::new(),
                },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.world().get::<StatusSnapshot>(request).is_none() {
            app.update();
            assert!(
                Instant::now() < deadline,
                "CLI status did not accept its source"
            );
            thread::sleep(Duration::from_millis(1));
        }
        if interruption == "cancel" {
            app.world_mut()
                .entity_mut(request)
                .insert(OperationState::Canceled);
        } else {
            app.world_mut().entity_mut(request).insert(Store::from((
                directory.path().join("replacement"),
                directory.path().join("other-home"),
            )));
        }
        while app.world().get::<CliOutcome>(request).is_none() {
            app.update();
            assert!(
                Instant::now() < deadline,
                "cancelled CLI status did not drain"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.world().get::<CliOutcome>(request).unwrap().0.is_err(),
            "{interruption}"
        );
        assert!(
            vmux_tool::Lease::try_from(&store.execution).is_ok(),
            "{interruption}"
        );
    }
}

#[test]
fn cli_imports_use_the_selected_store_and_preserve_existing_packages_and_brewfile_comments() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((directory.path(), directory.path()));
    let mut original = ToolsManifest::default();
    original = vmux_tool::ToolsManifest::from((mem::take(&mut original), "npm", "preserved", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &original)).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    for (command, path, contents) in [
        (
            "tool.import.homebrew",
            directory.path().join("input.Brewfile"),
            "tap \"homebrew/cask-fonts\"\n# keep\nbrew \"ripgrep\", link: false\n",
        ),
        (
            "tool.import.npm",
            directory.path().join("package.json"),
            r#"{"dependencies":{"eslint":"1"}}"#,
        ),
    ] {
        fs::write(&path, contents).unwrap();
        let entity = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: command.into(),
                    arguments: BTreeMap::from([("path".into(), vec![OsString::from(path)])]),
                },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.world().get::<CliOutcome>(entity).is_none() {
            app.update();
            assert!(Instant::now() < deadline, "CLI import did not complete");
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(app.world().get::<CliOutcome>(entity).unwrap().0, Ok(0));
        app.world_mut().despawn(entity);
    }
    let saved = ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron")).unwrap();
    assert_eq!(saved.packages["npm"], ["eslint", "preserved"]);
    assert_eq!(saved.packages["homebrew-formula"], ["ripgrep"]);
    assert_eq!(
        fs::read_to_string(store.paths.config_dir.join("tools/Brewfile")).unwrap(),
        "tap \"homebrew/cask-fonts\"\n# keep\nbrew \"ripgrep\", link: false\n"
    );
    assert!(!bool::from(&store.execution));
}

#[test]
fn status_holds_one_store_read_until_all_link_counts_are_reported() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let root = store.paths.config_dir.join("tools/dotfiles").join("shell");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&store.paths.home).unwrap();
    fs::write(root.join(".zshrc"), b"shell").unwrap();
    symlink(root.join(".zshrc"), store.paths.home.join(".zshrc")).unwrap();
    let mut manifest = ToolsManifest::default();
    manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
    <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    let status = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.status".into(),
                arguments: BTreeMap::new(),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<StatusSnapshot>(status).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "status did not accept its store read"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let disable = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("test.status.concurrent.disable").unwrap(),
            store.clone(),
            DisableDotfilePackage::new("shell"),
        ))
        .id();
    while app.world().get::<CliOutcome>(status).is_none() {
        assert!(store.paths.home.join(".zshrc").symlink_metadata().is_ok());
        assert!(
            ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron"))
                .unwrap()
                .dotfiles
                .packages
                .contains(&"shell".to_string())
        );
        app.update();
        assert!(Instant::now() < deadline, "shared status read deadlocked");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(status).unwrap().0, Ok(0));
    while app.world().get::<DisabledDotfilePackage>(disable).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "status did not release its lease"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(store.paths.home.join(".zshrc").symlink_metadata().is_err());
    assert!(
        ToolsManifest::try_from(&store.paths.config_dir.join("tools.ron"))
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
}

#[test]
fn cancelled_cli_dotfile_requests_return_errors_before_and_after_admission() {
    for (command, kind) in [
        ("tool.apply", "apply"),
        ("tool.unlink", "unlink"),
        ("tool.adopt", "adopt"),
        ("tool.import.dotfiles", "available"),
        ("tool.import.dotfiles", "physical"),
    ] {
        for admitted in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let store = Store::from((
                directory.path().join("config"),
                directory.path().join("home"),
            ));
            let root = store.paths.config_dir.join("tools/dotfiles").join("shell");
            fs::create_dir_all(&root).unwrap();
            fs::create_dir_all(&store.paths.home).unwrap();
            fs::write(root.join(".zshrc"), b"shell").unwrap();
            let original = store.paths.home.join(".adopt-original");
            fs::write(&original, b"original").unwrap();
            let input = directory.path().join("input");
            fs::create_dir_all(input.join("incoming")).unwrap();
            fs::write(input.join("incoming/.profile"), b"incoming").unwrap();
            let mut manifest = ToolsManifest::default();
            manifest = vmux_tool::ToolsManifest::from((mem::take(&mut manifest), "shell", true));
            <()>::try_from(vmux_tool::ManifestWrite(&store.paths, &manifest)).unwrap();
            let before = fs::read(store.paths.config_dir.join("tools.ron")).unwrap();
            let blocker = vmux_tool::Lease::try_from(&store.execution).unwrap();
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_manifest::RegistryPlugin,
                vmux_job::JobsPlugin,
                ToolCliPlugin,
            ));
            let mut arguments = BTreeMap::from([("package".into(), vec![OsString::from("shell")])]);
            if kind == "adopt" {
                arguments.insert("path".into(), vec![original.clone().into_os_string()]);
            } else if kind == "physical" {
                arguments.insert("path".into(), vec![input.into_os_string()]);
            }
            let request = app
                .world_mut()
                .spawn((
                    store.clone(),
                    CliInvocation {
                        command: command.into(),
                        arguments,
                    },
                ))
                .id();
            if admitted {
                let deadline = Instant::now() + Duration::from_secs(5);
                while app
                    .world()
                    .get::<vmux_tool::StoreOperation>(request)
                    .is_none()
                {
                    app.update();
                    assert!(Instant::now() < deadline, "CLI request was not admitted");
                }
            }
            app.world_mut()
                .entity_mut(request)
                .insert(OperationState::Canceled);
            drop(blocker);
            let deadline = Instant::now() + Duration::from_secs(5);
            while app.world().get::<CliOutcome>(request).is_none() {
                app.update();
                assert!(
                    Instant::now() < deadline,
                    "canceled CLI request did not drain"
                );
                thread::sleep(Duration::from_millis(1));
            }
            assert!(app.world().get::<CliOutcome>(request).unwrap().0.is_err());
            assert_eq!(
                fs::read(store.paths.config_dir.join("tools.ron")).unwrap(),
                before
            );
            assert!(store.paths.home.join(".zshrc").symlink_metadata().is_err());
            assert_eq!(fs::read(&original).unwrap(), b"original");
            assert!(
                !store
                    .paths
                    .config_dir
                    .join("tools/dotfiles")
                    .join("incoming")
                    .exists()
            );
            assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
        }
    }
}

#[test]
fn status_read_failures_and_pre_cancel_release_the_store() {
    for cancelled in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::from((
            directory.path().join("config"),
            directory.path().join("home"),
        ));
        fs::create_dir_all(store.paths.config_dir.join("tools")).unwrap();
        fs::write(
            store.paths.config_dir.join("tools.ron"),
            b"not a valid TOML document",
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_manifest::RegistryPlugin,
            vmux_job::JobsPlugin,
            ToolCliPlugin,
        ));
        let request = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: "tool.status".into(),
                    arguments: BTreeMap::new(),
                },
            ))
            .id();
        if cancelled {
            app.world_mut()
                .entity_mut(request)
                .insert(OperationState::Canceled);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.world().get::<CliOutcome>(request).is_none() {
            app.update();
            assert!(Instant::now() < deadline, "status failure did not return");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<CliOutcome>(request).unwrap().0.is_err());
        assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    }
}

#[test]
fn status_reports_package_directories_among_more_than_4096_ordinary_entries() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    fs::create_dir_all(store.paths.config_dir.join("tools/dotfiles").join("shell")).unwrap();
    for index in 0..4097 {
        fs::write(
            store
                .paths
                .config_dir
                .join("tools/dotfiles")
                .join(format!("entry-{index}")),
            b"ordinary",
        )
        .unwrap();
    }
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
        ToolCliPlugin,
    ));
    let request = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.status".into(),
                arguments: BTreeMap::new(),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(request).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "large-directory status did not complete"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
    let before = fs::read(store.paths.config_dir.join("tools.ron")).unwrap();
    let import = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.import.dotfiles".into(),
                arguments: BTreeMap::new(),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(import).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "oversized import did not refuse");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(app.world().get::<CliOutcome>(import).unwrap().0.is_err());
    assert_eq!(
        fs::read(store.paths.config_dir.join("tools.ron")).unwrap(),
        before
    );
    assert!(vmux_tool::Lease::try_from(&store.execution).is_ok());
}

#[test]
fn missing_cli_import_path_refuses_without_creating_storage() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((directory.path(), directory.path()));
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));
    for command in ["tool.import.homebrew", "tool.import.npm"] {
        let entity = app
            .world_mut()
            .spawn((
                store.clone(),
                CliInvocation {
                    command: command.into(),
                    arguments: BTreeMap::new(),
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<CliOutcome>(entity).unwrap().0.is_err());
    }
    assert!(!store.paths.config_dir.join("tools").exists());
    assert!(!bool::from(&store.execution));
}

#[test]
fn cli_mcp_commands_add_disable_and_remove_servers_in_ron() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let repo = directory.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ToolCliPlugin,
    ));

    let add = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.mcp.add".into(),
                arguments: BTreeMap::from([
                    ("id".into(), vec![OsString::from("linear-vmx")]),
                    (
                        "url".into(),
                        vec![OsString::from("https://mcp.linear.app/mcp")],
                    ),
                ]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(add).is_none() {
        app.update();
        assert!(Instant::now() < deadline, "tool.mcp.add did not complete");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(add).unwrap().0, Ok(0));
    let global = crate::ConfigFile::try_from(
        fs::read_to_string(store.paths.config_dir.join("mcp.ron"))
            .unwrap()
            .as_str(),
    )
    .unwrap();
    assert!(global.servers.contains_key("linear-vmx"));

    let disable = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.mcp.disable".into(),
                arguments: BTreeMap::from([
                    ("id".into(), vec![OsString::from("linear-vmx")]),
                    ("project".into(), vec![repo.clone().into_os_string()]),
                ]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(disable).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "tool.mcp.disable did not complete"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(disable).unwrap().0, Ok(0));
    let project = crate::ConfigFile::try_from(
        fs::read_to_string(repo.join(".vmux/mcp.ron"))
            .unwrap()
            .as_str(),
    )
    .unwrap();
    assert_eq!(
        project.servers.get("linear-vmx"),
        Some(&crate::ServerOverride::Disable)
    );

    let remove = app
        .world_mut()
        .spawn((
            store.clone(),
            CliInvocation {
                command: "tool.mcp.remove".into(),
                arguments: BTreeMap::from([("id".into(), vec![OsString::from("linear-vmx")])]),
            },
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<CliOutcome>(remove).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "tool.mcp.remove did not complete"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(remove).unwrap().0, Ok(0));
    let global = crate::ConfigFile::try_from(
        fs::read_to_string(store.paths.config_dir.join("mcp.ron"))
            .unwrap()
            .as_str(),
    )
    .unwrap();
    assert!(!global.servers.contains_key("linear-vmx"));
}
