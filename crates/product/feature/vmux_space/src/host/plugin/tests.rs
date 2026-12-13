use bevy_cef::prelude::Browsers;
use bevy_window::Window;
use vmux_ecs::profile::{ActiveProfile, Profile as EcsProfile, ProfileDirectories, ProfilePaths};
use vmux_layout::TabLayoutSpawnRequest;
use vmux_layout::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_layout::space::CurrentSpace;
use vmux_setting::{
    AgentSettings, BrowserSettings, SettingsSaveRequest, ShortcutSettings, SpaceOverrides,
    SpaceProject,
};

use super::*;

mod lifecycle;
mod projects;

fn test_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: "about:blank".to_string(),
            ..Default::default()
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: Default::default(),
        agent: AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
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
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            SpacePlugin,
        ))
        .add_message::<TabLayoutSpawnRequest>()
        .add_message::<SettingsSaveRequest>()
        .add_message::<PageOpenRequest>()
        .insert_resource(test_settings());
        app.world_mut().insert_non_send(Browsers::default());
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let root = app.world_mut().spawn(HostWindow(window)).id();
        let main = app.world_mut().spawn((Main, ChildOf(root))).id();
        let webview = app.world_mut().spawn(HostWindow(window)).id();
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
        fixture.app.insert_resource(settings);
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
        let space = vmux_setting::AppSettingsOps(self.app.world().resource::<AppSettings>())
            .space("work")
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
    if std::env::var_os("VMUX_SPACE_BOOTSTRAP_ORACLE").is_none() {
        let directory = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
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
            ProfileDirectories(ProfilePaths::current()),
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
