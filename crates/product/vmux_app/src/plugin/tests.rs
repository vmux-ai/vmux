#[cfg(any(feature = "layout", feature = "acp"))]
mod core_tests {
    use super::super::*;
    #[cfg(feature = "layout")]
    use bevy_app::PluginGroup;
    #[cfg(feature = "layout-runtime")]
    use bevy_ecs::prelude::{ChildOf, Name};
    #[cfg(all(feature = "acp", feature = "tool"))]
    use bevy_ecs::schedule::ScheduleLabel;
    #[cfg(feature = "layout-runtime")]
    use vmux_layout::{Pane, SelectRequest};

    #[cfg(feature = "layout-runtime")]
    #[test]
    fn core_selection_remains_headless_when_product_adapters_are_compiled() {
        let mut app = App::new();
        app.add_plugins(VmuxPlugin::builder().layout(true).build());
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

    #[cfg(feature = "layout")]
    #[test]
    fn vmux_plugin_group_supports_disable() {
        let mut app = App::new();
        app.add_plugins(
            VmuxPlugin::builder()
                .layout(true)
                .build()
                .build()
                .disable::<vmux_layout::LayoutPlugin>(),
        );
        app.update();
        assert!(app.is_plugin_added::<VmuxEcsPlugin>());
        assert!(!app.is_plugin_added::<vmux_layout::LayoutPlugin>());
    }

    #[cfg(feature = "layout")]
    #[test]
    fn enabling_layout_enables_ecs() {
        let options = VmuxPluginOptions::none().layout(true);

        assert!(options.layout);
        assert!(options.ecs);
    }

    #[cfg(feature = "layout")]
    #[test]
    fn disabling_ecs_disables_layout() {
        let options = VmuxPluginOptions::none().layout(true).ecs(false);

        assert!(!options.ecs);
        assert!(!options.layout);
    }

    #[cfg(feature = "acp")]
    #[test]
    fn enabling_acp_enables_transitive_dependencies() {
        let options = VmuxPluginOptions::none().acp(true);

        assert!(options.acp);
        assert!(options.command);
        assert!(options.ecs);
        assert!(options.layout);
        assert!(options.editor);
        assert!(options.history);
        assert!(options.knowledge);
        assert!(options.service);
        assert!(options.session);
        assert!(options.space);
        assert!(options.terminal);
    }

    #[cfg(feature = "acp")]
    #[test]
    fn disabling_layout_disables_transitive_dependents() {
        let options = VmuxPluginOptions::none().acp(true).layout(false);

        assert!(!options.layout);
        assert!(!options.editor);
        assert!(!options.space);
        assert!(!options.terminal);
        assert!(!options.acp);
        assert!(options.ecs);
        assert!(options.history);
        assert!(options.knowledge);
        assert!(options.service);
    }

    #[cfg(all(feature = "acp", feature = "tool"))]
    #[test]
    fn acp_and_tool_compose_without_duplicate_plugin_panics() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            VmuxPlugin::builder().acp(true).tool(true).build(),
        ));
        assert!(app.is_plugin_added::<vmux_acp::AcpPlugin>());
        assert!(app.is_plugin_added::<vmux_mcp::McpToolsPlugin>());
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

    #[cfg(all(
        feature = "cli",
        feature = "acp",
        feature = "account-local",
        feature = "jobs"
    ))]
    #[test]
    fn compiled_feature_suite_composes_without_duplicate_plugin_or_schedule_panics() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            VmuxPlugin::builder()
                .account_local(true)
                .jobs(true)
                .acp(true)
                .bookmark(true)
                .input(true)
                .editor(true)
                .knowledge(true)
                .simulator(true)
                .space(true)
                .team(true)
                .terminal(true)
                .tool(true)
                .vault(true)
                .build(),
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
        for explicit_jobs in [true, false] {
            let data = tempfile::tempdir().unwrap();
            let directory = data.path().join("profiles/personal");
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("display_name"), "Restored profile").unwrap();
            let mut app = App::new();
            let builder = VmuxPlugin::builder().account_local(true);
            let plugin = if explicit_jobs {
                builder.jobs(true).build()
            } else {
                builder.build()
            };
            app.add_plugins(plugin);
            let root = app
                .world_mut()
                .spawn(vmux_account::Root::at(data.path(), "personal"))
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
                .query_filtered::<(&vmux_ecs::ProfileId, &Name), With<vmux_account::Profile>>()
                .single(world)
                .unwrap();
            assert_eq!(id.0, "personal");
            assert_eq!(name.as_str(), "Restored profile");
        }
    }
}

#[cfg(feature = "daemon")]
mod profile_tests {
    use super::super::*;
    use bevy_app::Update;
    use bevy_ecs::prelude::*;
    use vmux_ecs::{
        ActivateRequest, LastActivatedAt, Operation, OperationCompleted, OperationState,
    };
    use vmux_feature::manifest::FeatureManifest;

    #[test]
    fn headless_profiles_preserve_core_lifecycles_and_select_their_cli_catalog() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _entered = runtime.enter();
        let profiles = [
            (VmuxPluginOptions::daemon(), false),
            #[cfg(feature = "cli")]
            (VmuxPluginOptions::cli(), true),
            #[cfg(feature = "mcp")]
            (VmuxPluginOptions::mcp(), true),
        ];
        for (options, tools) in profiles {
            let mut app = App::new();
            app.add_plugins(VmuxPlugin::builder().options(options).build());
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
                .spawn(Operation::bundle("profile.work").unwrap())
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
    use std::time::{Duration, Instant};
    use std::time::{SystemTime, UNIX_EPOCH};
    use vmux_feature::snapshot::Document;

    #[test]
    fn cloud_composition_revokes_availability_without_an_accepted_release_snapshot() {
        let mut app = App::new();
        app.add_plugins(VmuxPlugin::builder().jobs(true).account_cloud(true).build());
        app.finish();
        app.cleanup();
        app.world_mut()
            .spawn(vmux_feature::Provider::bundle("production"));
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
        app.add_plugins(VmuxPlugin::builder().jobs(true).account_cloud(true).build());
        #[cfg(feature = "feature-flags")]
        app.add_plugins(vmux_account::flags::FeatureFlagsPlugin);
        app.finish();
        app.cleanup();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world_mut();
            let ready = world
                .query_filtered::<Entity, (
                    With<vmux_feature::InstallationScope>,
                    With<vmux_feature::flag::Context>,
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
            .query_filtered::<&ChildOf, With<vmux_account::AccountCloudFlag>>()
            .single(world)
            .unwrap()
            .parent();
        let environment = world.get::<Name>(release).unwrap().as_str().to_string();
        app.world_mut()
            .entity_mut(release)
            .remove::<vmux_feature::http::Endpoint>();
        let other = app
            .world_mut()
            .spawn(vmux_feature::Provider::bundle("administration-only"))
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
                    .get::<vmux_feature::Generation>(provider)
                    .unwrap()
                    .0;
                app.world_mut().write_message(vmux_feature::Receive {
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
                            vmux_feature::flag::Configuration::boolean(decision),
                        )]),
                    },
                    source: vmux_feature::flag::Source::Cloud,
                });
            }
            app.world_mut().run_schedule(Update);
            let world = app.world_mut();
            let current = world
                .query_filtered::<&vmux_feature::Current, With<vmux_account::AccountCloudFlag>>()
                .single(world)
                .unwrap();
            assert_eq!(current.0, enabled);
        }
    }
}
