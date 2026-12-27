#[cfg(any(
    feature = "layout-runtime",
    feature = "cli",
    all(feature = "acp", feature = "tool"),
    feature = "desktop"
))]
mod core_tests {
    use super::super::*;
    #[cfg(feature = "cli")]
    use bevy_app::PluginGroup;
    #[cfg(feature = "layout-runtime")]
    use bevy_ecs::prelude::{ChildOf, Name};
    #[cfg(any(all(feature = "acp", feature = "tool"), feature = "desktop"))]
    use bevy_ecs::schedule::ScheduleLabel;
    #[cfg(feature = "layout-runtime")]
    use vmux_layout::{Pane, SelectRequest};

    #[cfg(feature = "layout-runtime")]
    #[test]
    fn core_selection_remains_headless_when_product_adapters_are_compiled() {
        let mut app = App::new();
        app.add_plugins((VmuxEcsPlugin, vmux_layout::LayoutPlugin { runtime: false }));
        let root = app
            .world_mut()
            .spawn(Name::new("Independent application"))
            .id();
        let pane = app.world_mut().spawn((Pane, ChildOf(root))).id();
        app.world_mut().write_message(SelectRequest { root, pane });
        app.update();
        assert!(app.world().get::<vmux_ecs::LastActivatedAt>(pane).is_some());
        assert!(!app.is_plugin_added::<vmux_layout::LayoutRuntimePlugin>());
    }

    #[cfg(feature = "cli")]
    #[test]
    fn cli_app_plugins_support_disable() {
        let mut app = App::new();
        app.add_plugins(CliAppPlugins.build().disable::<crate::VmuxToolPlugin>());
        app.update();
        assert!(app.is_plugin_added::<VmuxEcsPlugin>());
        assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
        assert!(
            app.world()
                .contains_resource::<vmux_ecs::FallbackErrorHandler>()
        );
        assert!(!app.is_plugin_added::<crate::VmuxToolPlugin>());
    }

    #[cfg(feature = "cli")]
    #[test]
    fn cli_app_plugins_handle_fallible_system_without_panicking() {
        fn fail_update() -> vmux_ecs::EcsResult {
            Err(vmux_ecs::BevyError::warning("recoverable cli error"))
        }

        let mut app = App::new();
        app.add_plugins(CliAppPlugins.build().disable::<crate::VmuxToolPlugin>())
            .add_systems(bevy_app::Update, fail_update);
        app.update();
        assert!(
            app.world()
                .contains_resource::<vmux_ecs::FallbackErrorHandler>()
        );
    }

    #[cfg(all(feature = "acp", feature = "tool"))]
    #[test]
    fn acp_and_tool_compose_without_duplicate_plugin_panics() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            VmuxEcsPlugin,
            vmux_job::JobsPlugin,
            vmux_project::ProjectPlugin,
            vmux_lsp::LspPlugin,
            vmux_flex::FlexPlugin,
            VmuxRuntimePlugin,
            vmux_command::CommandPlugin::default(),
            vmux_setting::SettingPlugin,
            vmux_session::SessionPlugin,
            vmux_layout::LayoutPlugin::default(),
        ))
        .add_plugins((
            vmux_mcp::McpPlugin,
            vmux_history::HistoryPlugin,
            vmux_knowledge::KnowledgePlugin,
            vmux_service::ServicePlugin,
            vmux_space::SpacePlugin,
            vmux_terminal::TerminalPlugin,
            vmux_editor::EditorPlugin,
            vmux_acp::AcpPlugin,
        ));
        assert!(app.is_plugin_added::<vmux_acp::AcpPlugin>());
        assert!(app.is_plugin_added::<vmux_mcp::McpPlugin>());
        assert!(app.is_plugin_added::<vmux_mcp::McpRegistryPlugin>());
        let mut schedules = app
            .world_mut()
            .remove_resource::<bevy_ecs::schedule::Schedules>()
            .unwrap();
        for label in [
            bevy_app::PreStartup.intern(),
            bevy_app::Startup.intern(),
            bevy_app::First.intern(),
            bevy_app::PreUpdate.intern(),
            bevy_app::Update.intern(),
            bevy_app::PostUpdate.intern(),
            bevy_app::Last.intern(),
        ] {
            if let Some(mut schedule) = schedules.remove(label) {
                let initialized = schedule.initialize(app.world_mut());
                assert!(
                    initialized.is_ok(),
                    "schedule {label:?} must initialize cleanly: {:?}",
                    initialized.err()
                );
            }
        }
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn compiled_feature_suite_composes_without_duplicate_plugin_or_schedule_panics() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            DesktopAppPlugins
                .build()
                .disable::<vmux_browser::BrowserPlugin>()
                .set(vmux_extension::ExtensionPlugin { host: false }),
        ));
        let mut schedules = app
            .world_mut()
            .remove_resource::<bevy_ecs::schedule::Schedules>()
            .unwrap();
        for label in [
            bevy_app::PreStartup.intern(),
            bevy_app::Startup.intern(),
            bevy_app::First.intern(),
            bevy_app::PreUpdate.intern(),
            bevy_app::Update.intern(),
            bevy_app::PostUpdate.intern(),
            bevy_app::Last.intern(),
        ] {
            if let Some(mut schedule) = schedules.remove(label) {
                let initialized = schedule.initialize(app.world_mut());
                assert!(
                    initialized.is_ok(),
                    "feature suite schedule {label:?} must initialize cleanly: {:?}",
                    initialized.err()
                );
            }
        }
    }
}

#[cfg(all(feature = "account-local", feature = "jobs"))]
mod composition_tests {
    use super::super::*;
    use bevy_ecs::prelude::{Name, With};
    use std::time::{Duration, Instant};

    #[test]
    fn shared_jobs_compose_with_account_local_and_restore_profiles() {
        let data = tempfile::tempdir().unwrap();
        let directory = data.path().join("profiles/personal");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("display_name"), "Restored profile").unwrap();
        let mut app = App::new();
        app.add_plugins((
            VmuxEcsPlugin,
            vmux_job::JobsPlugin,
            vmux_account::AccountPlugin {
                local: true,
                ..vmux_account::AccountPlugin::core()
            },
        ));
        let root = app
            .world_mut()
            .spawn(vmux_account::RootBundle::at(data.path(), "personal"))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app.world().get::<vmux_ecs::Ready>(root).is_some() {
                break;
            }
            if let Some(error) = app.world().get::<vmux_account::Error>(root) {
                panic!("account load failed: {:?}", error.0);
            }
            assert!(Instant::now() < deadline, "account load timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        let world = app.world_mut();
        let (id, name) = world
            .query_filtered::<(&vmux_contract::ProfileId, &Name), With<vmux_account::Profile>>()
            .single(world)
            .unwrap();
        assert_eq!(id.0, "personal");
        assert_eq!(name.as_str(), "Restored profile");
    }
}

#[cfg(feature = "daemon")]
mod profile_tests {
    use super::super::*;
    use bevy_app::Update;
    use bevy_ecs::prelude::*;
    use vmux_ecs::{
        ActivateRequest, LastActivatedAt, Operation, OperationBundle, OperationCompleted,
        OperationState,
    };
    use vmux_feature::manifest::FeatureManifest;

    #[test]
    fn headless_profiles_preserve_core_lifecycles_and_select_their_cli_catalog() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _entered = runtime.enter();
        let profiles = [
            false,
            #[cfg(feature = "cli")]
            true,
        ];
        for tools in profiles {
            let mut app = App::new();
            if tools {
                #[cfg(feature = "cli")]
                app.add_plugins(CliAppPlugins);
            } else {
                app.add_plugins(DaemonAppPlugins);
            }
            app.finish();
            app.cleanup();
            if !tools {
                app.world_mut()
                    .write_message(vmux_session::CreateRequest::new(
                        "Background task",
                        "Renderer-free mutation",
                        std::path::PathBuf::from("/tmp/headless-session"),
                        None,
                    ));
                app.world_mut().run_schedule(Update);
                let world = app.world_mut();
                let (id, name) = world
                    .query_filtered::<(&vmux_session::SessionId, &Name), With<vmux_session::Session>>()
                    .single(world)
                    .unwrap();
                assert_eq!(name.as_str(), "Background task");
                let id = id.clone();
                app.world_mut().write_message(vmux_session::RenameRequest {
                    id: id.clone(),
                    name: "Renamed without a page".into(),
                });
                app.world_mut().run_schedule(Update);
                let world = app.world_mut();
                let (current, name) = world
                    .query_filtered::<(&vmux_session::SessionId, &Name), With<vmux_session::Session>>()
                    .single(world)
                    .unwrap();
                assert_eq!(current, &id);
                assert_eq!(name.as_str(), "Renamed without a page");
            }
            #[cfg(feature = "runtime")]
            assert!(!app.is_plugin_added::<VmuxRuntimePlugin>());
            let mut catalog = Vec::new();
            let world = app.world_mut();
            for feature in world.query::<&FeatureManifest>().iter(world) {
                if let Some(cli) = &feature.cli {
                    for command in &cli.commands {
                        catalog.push(command.id.clone());
                    }
                }
            }
            catalog.sort();
            if tools {
                assert_eq!(
                    catalog,
                    [
                        "agent.ask",
                        "agent.bookmark",
                        "agent.browser",
                        "agent.knowledge",
                        "agent.layout",
                        "agent.notify",
                        "agent.profile",
                        "agent.project",
                        "agent.record",
                        "agent.screenshot",
                        "agent.session",
                        "agent.settings",
                        "agent.simulator",
                        "agent.space",
                        "agent.terminal",
                        "agent.ui",
                        "agent.vault",
                        "browser.open",
                        "container",
                        "mcp",
                        "mcp.proxy",
                        "remote.pair",
                        "service",
                        "tool"
                    ]
                );
            } else {
                assert!(catalog.is_empty());
            }
            let root = app.world_mut().spawn(LastActivatedAt(10)).id();
            let child = app
                .world_mut()
                .spawn((LastActivatedAt(10), ChildOf(root)))
                .id();
            app.world_mut().trigger(ActivateRequest { entity: child });
            app.world_mut().flush();
            let root_time = app.world().get::<LastActivatedAt>(root).unwrap().0;
            assert!(root_time > 10);
            assert_eq!(
                app.world().get::<LastActivatedAt>(child).unwrap().0,
                root_time
            );
            let operation = app
                .world_mut()
                .spawn(OperationBundle::try_new("profile.work").unwrap())
                .id();
            app.world_mut().trigger(OperationCompleted {
                entity: operation,
                result: Ok(()),
            });
            assert_eq!(
                app.world().get::<OperationState>(operation),
                Some(&OperationState::Succeeded)
            );
            app.world_mut().trigger(OperationCompleted {
                entity: operation,
                result: Err("late completion".into()),
            });
            assert_eq!(
                app.world().get::<OperationState>(operation),
                Some(&OperationState::Succeeded)
            );
        }
    }
}

#[cfg(all(feature = "account-cloud", feature = "jobs"))]
mod account_tests {
    use super::super::*;
    use bevy_app::Update;
    use bevy_ecs::prelude::*;
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use vmux_flag::snapshot::Document;

    #[test]
    fn cloud_composition_revokes_availability_without_an_accepted_release_snapshot() {
        let mut app = App::new();
        app.add_plugins((
            VmuxEcsPlugin,
            vmux_job::JobsPlugin,
            vmux_account::AccountPlugin {
                profile_binding: false,
                feature_flags: false,
                ..Default::default()
            },
        ));
        app.finish();
        app.cleanup();
        app.world_mut()
            .spawn(vmux_flag::ProviderBundle::new("production"));
        let root = app
            .world_mut()
            .spawn((vmux_account::Root, vmux_account::CloudAvailable))
            .id();
        app.world_mut().run_schedule(Update);
        assert!(
            app.world()
                .get::<vmux_account::CloudAvailable>(root)
                .is_none()
        );
    }

    #[test]
    fn cloud_gate_keeps_its_release_source_when_administration_adds_another_provider() {
        let mut app = App::new();
        app.add_plugins((VmuxEcsPlugin, vmux_job::JobsPlugin));
        #[cfg(feature = "feature-flags")]
        app.add_plugins((vmux_flex::FlexPlugin, VmuxRuntimePlugin));
        app.add_plugins(vmux_account::AccountPlugin {
            profile_binding: false,
            feature_flags: cfg!(feature = "feature-flags"),
            ..Default::default()
        });
        app.finish();
        app.cleanup();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world_mut();
            let ready = world
                .query_filtered::<Entity, (
                    With<vmux_flag::InstallationScope>,
                    With<vmux_flag::flag::Context>,
                )>()
                .iter(world)
                .next()
                .is_some();
            if ready {
                break;
            }
            assert!(Instant::now() < deadline, "installation identity timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        let world = app.world_mut();
        let release = world
            .query_filtered::<&ChildOf, With<vmux_account::AccountCloudToggle>>()
            .single(world)
            .unwrap()
            .parent();
        let environment = world.get::<Name>(release).unwrap().as_str().to_string();
        app.world_mut()
            .entity_mut(release)
            .remove::<vmux_flag::http::Endpoint>();
        let other = app
            .world_mut()
            .spawn(vmux_flag::ProviderBundle::new("administration-only"))
            .id();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        app.update();
        for (index, enabled) in [true, false].into_iter().enumerate() {
            for (provider, name, decision) in [
                (release, environment.as_str(), enabled),
                (other, "administration-only", !enabled),
            ] {
                let generation = app
                    .world()
                    .get::<vmux_flag::Generation>(provider)
                    .unwrap()
                    .0;
                app.world_mut().write_message(vmux_flag::Receive {
                    receipt: None,
                    provider,
                    generation,
                    document: Document {
                        schema_version: 1,
                        environment: name.into(),
                        revision: index as u64 + 1,
                        issued_at: now,
                        valid_until: now + 600,
                        flags: BTreeMap::from([(
                            "account.cloud".into(),
                            vmux_flag::flag::Configuration::boolean(decision),
                        )]),
                    },
                    source: vmux_flag::flag::Source::Cloud,
                });
            }
            app.world_mut().run_schedule(Update);
            let world = app.world_mut();
            let current = world
                .query_filtered::<&vmux_flag::Current, With<vmux_account::AccountCloudToggle>>()
                .single(world)
                .unwrap();
            assert_eq!(current.0, enabled);
        }
    }
}
