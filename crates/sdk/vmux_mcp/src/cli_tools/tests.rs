use super::*;
use crate::dotfiles::{DisableDotfilePackage, DisabledDotfilePackage};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::time::{Duration, Instant};
use vmux_ecs::OperationState;

#[test]
fn cli_adoption_uses_the_selected_home_and_commits_after_linking() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    store
        .paths
        .write_manifest(&ToolsManifest::default())
        .unwrap();
    std::fs::create_dir_all(store.paths.home()).unwrap();
    let source = store.paths.home().join(".adopt-qa");
    std::fs::write(&source, b"original").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert!(source.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&source).unwrap(), b"original");
    assert_eq!(
        std::fs::read(store.paths.dotfiles_dir().join("shell/.adopt-qa")).unwrap(),
        b"original"
    );
    assert_eq!(
        ToolsManifest::read(&store.paths.manifest_path())
            .unwrap()
            .dotfiles
            .packages,
        ["shell"]
    );
    assert!(store.execution.lease().is_some());
}

#[test]
fn cli_available_import_uses_the_selected_store_and_preserves_other_packages() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let mut manifest = ToolsManifest::default();
    manifest = std::mem::take(&mut manifest).with_package("npm", "preserved", true);
    store.paths.write_manifest(&manifest).unwrap();
    let package = store.paths.dotfiles_dir().join("shell");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join(".zshrc"), b"shell").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    let saved = ToolsManifest::read(&store.paths.manifest_path()).unwrap();
    assert_eq!(saved.dotfiles.packages, ["shell"]);
    assert_eq!(saved.packages["npm"], ["preserved"]);
    assert!(store.execution.lease().is_some());
}

#[test]
fn cli_physical_import_uses_the_selected_store_and_refuses_duplicate_packages() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let mut manifest = ToolsManifest::default();
    manifest = std::mem::take(&mut manifest).with_package("npm", "preserved", true);
    store.paths.write_manifest(&manifest).unwrap();
    let input = directory.path().join("input");
    std::fs::create_dir_all(input.join("shell")).unwrap();
    std::fs::write(input.join("shell/.zshrc"), b"shell").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            app.world().get::<CliOutcome>(request).unwrap().0.is_err(),
            duplicate
        );
        assert_eq!(
            std::fs::read(store.paths.dotfiles_dir().join("shell/.zshrc")).unwrap(),
            b"shell"
        );
        let saved = ToolsManifest::read(&store.paths.manifest_path()).unwrap();
        assert_eq!(saved.dotfiles.packages, ["shell"]);
        assert_eq!(saved.packages["npm"], ["preserved"]);
        assert!(store.execution.lease().is_some());
        app.world_mut().despawn(request);
    }
}

#[test]
fn cli_apply_and_unlink_share_dotfile_operations_for_the_selected_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let mut manifest = ToolsManifest::default();
    manifest = std::mem::take(&mut manifest).with_dotfile_package("shell", true);
    store.paths.write_manifest(&manifest).unwrap();
    let source = store.paths.dotfiles_dir().join("shell/.zshrc");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, b"shell").unwrap();
    let target = store.paths.home().join(".zshrc");
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
        if command == "tool.apply" {
            assert_eq!(std::fs::read(&target).unwrap(), b"shell");
            assert_eq!(
                vmux_path::PathIdentity::resolve(&target),
                vmux_path::PathIdentity::resolve(&source)
            );
        } else {
            assert!(target.symlink_metadata().is_err());
            assert!(
                ToolsManifest::read(&store.paths.manifest_path())
                    .unwrap()
                    .dotfiles
                    .packages
                    .is_empty()
            );
        }
        assert!(store.execution.lease().is_some(), "{command}");
        app.world_mut().despawn(request);
    }
}

#[test]
fn cli_status_uses_canonical_dotfile_plans_for_the_selected_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let mut manifest = ToolsManifest::default();
    manifest = std::mem::take(&mut manifest).with_dotfile_package("shell", true);
    manifest = std::mem::take(&mut manifest).with_dotfile_package("missing", true);
    store.paths.write_manifest(&manifest).unwrap();
    let package = store.paths.dotfiles_dir().join("shell");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join(".zshrc"), b"shell").unwrap();
    let before = std::fs::read(store.paths.manifest_path()).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert_eq!(std::fs::read(store.paths.manifest_path()).unwrap(), before);
    assert!(store.execution.lease().is_some());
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
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        store
            .paths
            .write_manifest(&ToolsManifest::default())
            .unwrap();
        let package = store.paths.dotfiles_dir().join("shell");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join(".zshrc"), b"shell").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_feature::RegistryPlugin,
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
            std::thread::sleep(Duration::from_millis(1));
        }
        if interruption == "cancel" {
            app.world_mut()
                .entity_mut(request)
                .insert(OperationState::Canceled);
        } else {
            app.world_mut().entity_mut(request).insert(ToolStore::new(
                directory.path().join("replacement"),
                directory.path().join("other-home"),
            ));
        }
        while app.world().get::<CliOutcome>(request).is_none() {
            app.update();
            assert!(
                Instant::now() < deadline,
                "cancelled CLI status did not drain"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.world().get::<CliOutcome>(request).unwrap().0.is_err(),
            "{interruption}"
        );
        assert!(store.execution.lease().is_some(), "{interruption}");
    }
}

#[test]
fn cli_imports_use_the_selected_store_and_preserve_existing_packages_and_brewfile_comments() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(directory.path(), directory.path());
    let mut original = ToolsManifest::default();
    original = std::mem::take(&mut original).with_package("npm", "preserved", true);
    store.paths.write_manifest(&original).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::fs::write(&path, contents).unwrap();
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
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(app.world().get::<CliOutcome>(entity).unwrap().0, Ok(0));
        app.world_mut().despawn(entity);
    }
    let saved = ToolsManifest::read(&store.paths.manifest_path()).unwrap();
    assert_eq!(saved.packages["npm"], ["eslint", "preserved"]);
    assert_eq!(saved.packages["homebrew-formula"], ["ripgrep"]);
    assert_eq!(
        std::fs::read_to_string(store.paths.brewfile_path()).unwrap(),
        "tap \"homebrew/cask-fonts\"\n# keep\nbrew \"ripgrep\", link: false\n"
    );
    assert!(!store.execution.is_busy());
}

#[test]
fn status_holds_one_store_read_until_all_link_counts_are_reported() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let root = store.paths.dotfiles_dir().join("shell");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(store.paths.home()).unwrap();
    std::fs::write(root.join(".zshrc"), b"shell").unwrap();
    std::os::unix::fs::symlink(root.join(".zshrc"), store.paths.home().join(".zshrc")).unwrap();
    let mut manifest = ToolsManifest::default();
    manifest = std::mem::take(&mut manifest).with_dotfile_package("shell", true);
    store.paths.write_manifest(&manifest).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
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
        assert!(store.paths.home().join(".zshrc").symlink_metadata().is_ok());
        assert!(
            ToolsManifest::read(&store.paths.manifest_path())
                .unwrap()
                .dotfiles
                .packages
                .contains(&"shell".to_string())
        );
        app.update();
        assert!(Instant::now() < deadline, "shared status read deadlocked");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(status).unwrap().0, Ok(0));
    while app.world().get::<DisabledDotfilePackage>(disable).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "status did not release its lease"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        store
            .paths
            .home()
            .join(".zshrc")
            .symlink_metadata()
            .is_err()
    );
    assert!(
        ToolsManifest::read(&store.paths.manifest_path())
            .unwrap()
            .dotfiles
            .packages
            .is_empty()
    );
    assert!(store.execution.lease().is_some());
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
            let store = ToolStore::new(
                directory.path().join("config"),
                directory.path().join("home"),
            );
            let root = store.paths.dotfiles_dir().join("shell");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::create_dir_all(store.paths.home()).unwrap();
            std::fs::write(root.join(".zshrc"), b"shell").unwrap();
            let original = store.paths.home().join(".adopt-original");
            std::fs::write(&original, b"original").unwrap();
            let input = directory.path().join("input");
            std::fs::create_dir_all(input.join("incoming")).unwrap();
            std::fs::write(input.join("incoming/.profile"), b"incoming").unwrap();
            let mut manifest = ToolsManifest::default();
            manifest = std::mem::take(&mut manifest).with_dotfile_package("shell", true);
            store.paths.write_manifest(&manifest).unwrap();
            let before = std::fs::read(store.paths.manifest_path()).unwrap();
            let blocker = store.execution.lease().unwrap();
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_feature::RegistryPlugin,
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
                    .get::<vmux_tool::ToolStoreOperation>(request)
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
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(app.world().get::<CliOutcome>(request).unwrap().0.is_err());
            assert_eq!(std::fs::read(store.paths.manifest_path()).unwrap(), before);
            assert!(
                store
                    .paths
                    .home()
                    .join(".zshrc")
                    .symlink_metadata()
                    .is_err()
            );
            assert_eq!(std::fs::read(&original).unwrap(), b"original");
            assert!(!store.paths.dotfiles_dir().join("incoming").exists());
            assert!(store.execution.lease().is_some());
        }
    }
}

#[test]
fn status_read_failures_and_pre_cancel_release_the_store() {
    for cancelled in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        std::fs::create_dir_all(store.paths.root()).unwrap();
        std::fs::write(store.paths.manifest_path(), b"not a valid TOML document").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_feature::RegistryPlugin,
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
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<CliOutcome>(request).unwrap().0.is_err());
        assert!(store.execution.lease().is_some());
    }
}

#[test]
fn status_reports_package_directories_among_more_than_4096_ordinary_entries() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    std::fs::create_dir_all(store.paths.dotfiles_dir().join("shell")).unwrap();
    for index in 0..4097 {
        std::fs::write(
            store.paths.dotfiles_dir().join(format!("entry-{index}")),
            b"ordinary",
        )
        .unwrap();
    }
    store
        .paths
        .write_manifest(&ToolsManifest::default())
        .unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(request).unwrap().0, Ok(0));
    assert!(store.execution.lease().is_some());
    let before = std::fs::read(store.paths.manifest_path()).unwrap();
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(app.world().get::<CliOutcome>(import).unwrap().0.is_err());
    assert_eq!(std::fs::read(store.paths.manifest_path()).unwrap(), before);
    assert!(store.execution.lease().is_some());
}

#[test]
fn missing_cli_import_path_refuses_without_creating_storage() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(directory.path(), directory.path());
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
    assert!(!store.paths.root().exists());
    assert!(!store.execution.is_busy());
}

#[test]
fn cli_mcp_commands_add_disable_and_remove_servers_in_ron() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    let repo = directory.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(add).unwrap().0, Ok(0));
    let global = crate::McpConfigFile::parse(
        &std::fs::read_to_string(store.paths.config_dir().join("mcp.ron")).unwrap(),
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(disable).unwrap().0, Ok(0));
    let project =
        crate::McpConfigFile::parse(&std::fs::read_to_string(repo.join(".vmux/mcp.ron")).unwrap())
            .unwrap();
    assert_eq!(
        project.servers.get("linear-vmx"),
        Some(&crate::McpServerOverride::Disable)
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.world().get::<CliOutcome>(remove).unwrap().0, Ok(0));
    let global = crate::McpConfigFile::parse(
        &std::fs::read_to_string(store.paths.config_dir().join("mcp.ron")).unwrap(),
    )
    .unwrap();
    assert!(!global.servers.contains_key("linear-vmx"));
}
