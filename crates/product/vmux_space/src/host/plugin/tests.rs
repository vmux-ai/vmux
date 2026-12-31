use std::env;
use std::process;

use bevy_window::Window;
use vmux_cef::prelude::Browsers;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::layout::TabLayoutSpawnRequest;
use vmux_contract::layout::space::CurrentSpace;
use vmux_contract::layout::window::WindowHost;
use vmux_git::worktree;
use vmux_manifest::command::CommandRuntimePlugin;
use vmux_manifest::settings::{SettingsSaveRequest, SettingsSection};
use vmux_profile::{ActiveProfile, Paths, Profile as EcsProfile, ProfileDirectories};
use vmux_test::{TempDir, TestCorePlugins};

use crate::settings::{GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceOverrides, SpaceProject};

use super::*;

mod lifecycle;
mod projects;

fn test_settings() -> SpaceConfig {
    SpaceConfig::default()
}

struct IdentityFixture {
    app: App,
    window: Entity,
    main: Entity,
    webview: Entity,
}

impl IdentityFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                TestCorePlugins,
                AgentRequestDispatchPlugin,
                vmux_manifest::RegistryPlugin,
                worktree::JobsPlugin,
                CommandRuntimePlugin,
                worktree::CheckoutPlugin,
            ),
            SpacePlugin,
        ))
        .add_message::<TabLayoutSpawnRequest>()
        .add_message::<SettingsSaveRequest>()
        .add_message::<PageOpenRequest>();
        app.world_mut()
            .query::<&mut GlobalStartupUrl>()
            .single_mut(app.world_mut())
            .unwrap()
            .0 = "about:blank".to_string();
        <SpaceConfig as SettingsSection>::set_in(test_settings(), app.world_mut());
        app.world_mut().insert_non_send(Browsers::default());
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let root = app.world_mut().spawn(WindowHost(window)).id();
        let main = app.world_mut().spawn((Main, ChildOf(root))).id();
        let webview = app.world_mut().spawn(WindowHost(window)).id();
        Self {
            app,
            window,
            main,
            webview,
        }
    }

    fn with_projects(active: &str, projects: Vec<SpaceProject>) -> Self {
        let mut fixture = Self::new();
        let mut settings = test_settings();
        settings.spaces.insert(
            "work".into(),
            SpaceOverrides {
                projects,
                active_project: Some(active.into()),
                ..Default::default()
            },
        );
        <SpaceConfig as SettingsSection>::set_in(settings, fixture.app.world_mut());
        fixture.app.world_mut().spawn((
            Space,
            SpaceId("work".into()),
            Name::new("Work"),
            Profile {
                name: "Personal".into(),
            },
            CurrentSpace,
        ));
        fixture
    }

    fn request<T: Send + Sync + 'static>(&mut self, payload: T) {
        self.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: Entity::PLACEHOLDER,
            payload,
        });
        self.app.world_mut().flush();
    }

    fn project_state(&self) -> (Vec<String>, Option<String>) {
        let config = self
            .app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<SpaceConfig>())
            .unwrap();
        let space = SpaceKey::try_from((&SpaceKey("work".to_string()), &config.spaces))
            .ok()
            .and_then(|key| config.spaces.get(&key.0))
            .expect("space");
        (
            space
                .projects
                .iter()
                .map(|project| project.path.clone())
                .collect(),
            space.active_project.clone(),
        )
    }

    fn create(&mut self, name: &str) {
        self.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: self.webview,
            payload: SpaceCreateRequest { name: name.into() },
        });
        self.app.world_mut().flush();
    }

    fn rows(&mut self) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        let world = self.app.world_mut();
        for (id, name) in world
            .query_filtered::<(&SpaceId, &Name), With<Space>>()
            .iter(world)
        {
            rows.push((id.0.clone(), name.as_str().into()));
        }
        rows.sort();
        rows
    }
}

#[test]
fn bootstrap_preserves_profile_identity_and_refuses_existing_or_restored_spaces() {
    if env::var_os("VMUX_SPACE_BOOTSTRAP_ORACLE").is_none() {
        let directory = TempDir::new("vmux-space-bootstrap").unwrap();
        let output = process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "host::plugin::tests::bootstrap_preserves_profile_identity_and_refuses_existing_or_restored_spaces",
                "--nocapture",
            ])
            .env("VMUX_SPACE_BOOTSTRAP_ORACLE", "1")
            .env("VMUX_TEST", "1")
            .env("VMUX_DATA_DIR", directory.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    for case in 0..3 {
        let mut fixture = IdentityFixture::new();
        fixture.app.world_mut().spawn((
            ActiveProfile(EcsProfile::current()),
            ProfileDirectories(Paths::current()),
            Name::new("Team"),
        ));
        if case == 1 {
            fixture
                .app
                .world_mut()
                .spawn((Space, SpaceId("saved".into()), Name::new("Saved")));
        } else if case == 2 {
            fixture.app.add_systems(
                Startup,
                (|mut restore: Single<&mut WorkspaceRestore>| {
                    restore.store_present = true;
                })
                .after(LayoutStartupSet::Store)
                .before(ensure_bootstrap),
            );
        }
        fixture.app.world_mut().run_schedule(Startup);
        match case {
            0 => {
                let world = fixture.app.world_mut();
                let mut seeded: Vec<(u32, String, String, String, bool)> = world
                    .query_filtered::<(&Order, &SpaceId, &Name, &Profile, Has<Active>), With<Space>>()
                    .iter(world)
                    .map(|(order, id, name, profile, active)| {
                        (
                            order.0,
                            id.0.clone(),
                            name.as_str().to_owned(),
                            profile.name.clone(),
                            active,
                        )
                    })
                    .collect();
                seeded.sort_by_key(|(order, _, _, _, _)| *order);
                assert_eq!(
                    seeded,
                    vec![
                        (0, "space-1".into(), "Personal".into(), "Team".into(), true),
                        (1, "work".into(), "Work".into(), "Team".into(), false),
                    ]
                );
            }
            1 => assert_eq!(fixture.rows(), [("saved".into(), "Saved".into())]),
            _ => assert!(fixture.rows().is_empty()),
        }
    }
}
