use crate::settings::{SpaceConfig, SpaceKey, SpaceOverrides};
use bevy_ecs::system::RunSystemOnce;
use bevy_window::PrimaryWindow;
use vmux_api::protocol::AgentCommandTool;
use vmux_cef::core::prelude::EmbeddedHost;
use vmux_cef::core::prelude::EmbeddedHosts;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::layout::TabLayoutSpawnRequest;
use vmux_contract::layout::space::{CurrentSpace, SpaceBundle, SpaceOfflineMode};
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::{WindowHierarchy, WindowHost};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PageManifest, PageManifestDocument};
use vmux_ecs::time;
use vmux_manifest::command::CommandDefinition;
use vmux_manifest::manifest::FeatureManifest;
use vmux_manifest::settings::SettingsSection;

use super::super::lifecycle::SpaceLifecyclePlugin;
use super::super::surface::SpaceForm;
use super::super::*;
use super::IdentityFixture;

#[test]
fn space_mcp_definition_dispatches_to_the_typed_request() {
    let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
    let definitions = manifest
        .commands
        .iter()
        .cloned()
        .map(CommandDefinition::from)
        .collect::<Vec<_>>();
    let tools = definitions
        .iter()
        .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
        .filter(|tool| {
            let invocation = CommandInvocation::from((Entity::PLACEHOLDER, &tool.name));
            OpenRequest::try_from(&invocation).is_ok()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        ["open_in_new_space"],
    );
    let invocation = CommandInvocation {
        caller: Entity::PLACEHOLDER,
        id: "open_in_new_space".into(),
        arguments: vmux_ecs::JsonArguments(serde_json::json!({"url": "https://vmux.ai"})),
    };
    assert!(OpenRequest::try_from(&invocation).is_ok());
}

#[test]
fn registers_spaces_host_before_cef_embedded_hosts_are_read() {
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            vmux_manifest::RegistryPlugin,
        ),
        SpacePlugin,
    ));
    let mut query = app.world_mut().query::<&PageManifest>();
    let hosts = EmbeddedHosts(
        query
            .iter(app.world())
            .map(|manifest| EmbeddedHost {
                host: manifest.asset_host.to_string(),
                default_document: PageManifestDocument::from(manifest).0,
            })
            .collect(),
    );

    let entry = hosts.0.iter().find(|entry| entry.host == "spaces").unwrap();
    assert_eq!(entry.default_document, "spaces/index.html");
}

#[test]
fn creation_uses_canonical_global_ids_and_preserves_nested_namespaces() {
    let mut fixture = IdentityFixture::new();
    fixture.app.world_mut().spawn((
        Space,
        SpaceId("org-name/repo".into()),
        Name::new("existing"),
    ));
    fixture.app.world_mut().spawn((
        Space,
        SpaceId("org-name/repo-2".into()),
        Name::new("existing suffix"),
    ));
    fixture.create("Org Name/Repo!");
    fixture.create("a//b/");
    fixture.create("!!!");
    fixture.create("Client A!");
    fixture.create("Client A!");
    assert_eq!(
        fixture.rows(),
        [
            ("a/b".into(), "a/b".into()),
            ("client-a".into(), "client-a".into()),
            ("client-a-2".into(), "client-a-2".into()),
            ("org-name/repo".into(), "existing".into()),
            ("org-name/repo-2".into(), "existing suffix".into()),
            ("org-name/repo-3".into(), "org-name/repo-3".into()),
            ("space".into(), "space".into()),
        ]
    );
    let world = fixture.app.world_mut();
    let (entity, id, parent) = world
        .query_filtered::<(Entity, &SpaceId, &ChildOf), (With<Space>, With<Active>)>()
        .single(world)
        .unwrap();
    assert_eq!(id.0, "client-a-2");
    assert_eq!(parent.parent(), fixture.main);
    let requests = world.resource::<Messages<TabLayoutSpawnRequest>>();
    let mut cursor = requests.get_cursor();
    let request = cursor.read(requests).last().unwrap();
    assert_eq!(request.space, entity);
    assert_eq!(request.primary_window, fixture.window);
}

#[test]
fn creation_uses_the_new_identity_for_startup_overrides() {
    let directory = vmux_test::TempDir::new("vmux-space-lifecycle").unwrap();
    let path = directory.path().to_string_lossy().to_string();
    let mut fixture = IdentityFixture::new();
    <SpaceConfig as SettingsSection>::get_mut_in(fixture.app.world_mut())
        .unwrap()
        .spaces
        .insert(
            "work-2".into(),
            SpaceOverrides {
                startup_dir: Some(path.clone()),
                ..Default::default()
            },
        );
    fixture.create("Work");
    fixture.create("Work");
    let requests = fixture
        .app
        .world()
        .resource::<Messages<TabLayoutSpawnRequest>>();
    let mut cursor = requests.get_cursor();
    let request = cursor.read(requests).last().unwrap();
    assert_eq!(request.startup_dir.as_deref(), Some(directory.path()));
}

#[test]
fn open_in_new_space_uses_registered_creation_and_the_requested_url() {
    let mut fixture = IdentityFixture::new();
    fixture.app.world_mut().write_message(OpenRequest {
        url: Some("https://example.com/requested".into()),
    });
    fixture.app.world_mut().run_schedule(Update);
    assert_eq!(fixture.rows().len(), 1);
    let world = fixture.app.world_mut();
    let (space, parent) = world
        .query_filtered::<(Entity, &ChildOf), (With<Space>, With<Active>)>()
        .single(world)
        .unwrap();
    assert_eq!(parent.parent(), fixture.main);
    let requests = world.resource::<Messages<TabLayoutSpawnRequest>>();
    let mut cursor = requests.get_cursor();
    let request = cursor.read(requests).last().unwrap();
    assert_eq!(request.space, space);
    assert_eq!(request.primary_window, fixture.window);
    assert_eq!(
        request.content.url.as_deref(),
        Some("https://example.com/requested")
    );
}

#[test]
fn offline_mode_request_updates_space_component_and_persists_settings() {
    let mut fixture = IdentityFixture::new();
    fixture.create("Vault");
    fixture
        .app
        .world_mut()
        .write_message(crate::event::SpaceOfflineModeRequest {
            space_id: "vault".into(),
            offline_only: true,
        });
    fixture.app.world_mut().run_schedule(Update);
    let world = fixture.app.world_mut();
    let offline = world
        .query_filtered::<(&SpaceId, &SpaceOfflineMode), With<Space>>()
        .iter(world)
        .find(|(id, _)| id.0 == "vault")
        .map(|(_, mode)| mode.0)
        .expect("vault space entity");
    assert!(offline);
    let spaces = &<SpaceConfig as SettingsSection>::get_in(fixture.app.world_mut())
        .unwrap()
        .spaces;
    assert!(
        SpaceKey::try_from((&SpaceKey("vault".to_string()), spaces))
            .ok()
            .and_then(|key| spaces.get(&key.0))
            .is_some_and(|overrides| overrides.offline_only)
    );
}

#[test]
fn form_regeneration_excludes_canonical_names_and_current_drafts() {
    let mut fixture = IdentityFixture::new();
    for name in [
        "mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune", "ceres",
        "pluto", "haumea", "makemake", "eris",
    ] {
        fixture
            .app
            .world_mut()
            .spawn((Space, SpaceId(name.into()), Name::new(name)));
    }
    fixture.app.world_mut().trigger(vmux_ecs::UiEvent {
        page: fixture.webview,
        payload: SpaceFormOpenRequest {
            space_id: None,
            draft: String::new(),
        },
    });
    fixture.app.world_mut().flush();
    for _ in 0..20 {
        let previous = fixture
            .app
            .world()
            .get::<SpaceForm>(fixture.webview)
            .unwrap()
            .0
            .clone();
        fixture.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: fixture.webview,
            payload: SpaceFormRegenerateRequest,
        });
        fixture.app.world_mut().flush();
        let next = &fixture
            .app
            .world()
            .get::<SpaceForm>(fixture.webview)
            .unwrap()
            .0;
        assert_ne!(next.suggestion, previous.suggestion);
        assert_ne!(next.suggestion, previous.draft);
        assert_eq!(next.draft, next.suggestion);
        let name = next.suggestion.clone();
        assert!(!fixture.rows().iter().any(|(_, existing)| existing == &name));
    }
}

#[test]
fn main_for_window_walks_through_the_main_column() {
    let mut app = App::new();
    let window = app.world_mut().spawn_empty().id();
    let root = app.world_mut().spawn(WindowHost(window)).id();
    let column = app.world_mut().spawn(ChildOf(root)).id();
    let main = app.world_mut().spawn((Main, ChildOf(column))).id();

    let resolved = app
        .world_mut()
        .run_system_once(
            move |mains: Query<Entity, With<Main>>, hierarchy: WindowHierarchy| {
                mains
                    .iter()
                    .find(|entity| hierarchy.get(*entity) == Some(window))
            },
        )
        .unwrap();

    assert_eq!(resolved, Some(main));
}

#[test]
fn attaching_a_shared_space_creates_a_window_local_view() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
        SpaceLifecyclePlugin,
    ));
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    app.world_mut().entity_mut(second_window).insert(Active);
    let first_root = app.world_mut().spawn(WindowHost(first_window)).id();
    let second_root = app.world_mut().spawn(WindowHost(second_window)).id();
    let first_column = app.world_mut().spawn(ChildOf(first_root)).id();
    let second_column = app.world_mut().spawn(ChildOf(second_root)).id();
    let first_main = app.world_mut().spawn((Main, ChildOf(first_column))).id();
    let second_main = app.world_mut().spawn((Main, ChildOf(second_column))).id();
    app.world_mut().spawn((
        SpaceId("shared".to_string()),
        Name::new("shared"),
        Order(0),
        Active,
        SpaceBundle::default(),
        ChildOf(first_main),
    ));
    let previous = app
        .world_mut()
        .spawn((
            SpaceId("second".to_string()),
            Name::new("second"),
            Order(0),
            Active,
            SpaceBundle::default(),
            ChildOf(second_main),
        ))
        .id();
    let webview = app.world_mut().spawn(WindowHost(second_window)).id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: SpaceAttachRequest {
            space_id: "shared".to_string(),
        },
    });
    app.update();

    let shared_views: Vec<(Entity, Entity, bool)> = app
        .world_mut()
        .query_filtered::<(Entity, &ChildOf, Has<Active>), With<Space>>()
        .iter(app.world())
        .filter_map(|(entity, parent, active)| {
            let id = app.world().get::<SpaceId>(entity)?;
            (id.0 == "shared").then_some((entity, parent.parent(), active))
        })
        .collect();
    assert_eq!(shared_views.len(), 2);
    assert!(
        shared_views
            .iter()
            .any(|(_, parent, active)| *parent == first_main && *active)
    );
    assert!(
        shared_views
            .iter()
            .any(|(_, parent, active)| *parent == second_main && *active)
    );
    assert!(!app.world().entity(previous).contains::<Active>());
}

#[test]
fn deleting_a_shared_space_removes_every_view_and_activates_local_fallbacks() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
        SpaceLifecyclePlugin,
    ));
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    app.world_mut().entity_mut(second_window).insert(Active);
    let first_root = app.world_mut().spawn(WindowHost(first_window)).id();
    let second_root = app.world_mut().spawn(WindowHost(second_window)).id();
    let first_main = app.world_mut().spawn((Main, ChildOf(first_root))).id();
    let second_main = app.world_mut().spawn((Main, ChildOf(second_root))).id();
    for main in [first_main, second_main] {
        app.world_mut().spawn((
            SpaceId("shared".to_string()),
            Name::new("shared"),
            Order(0),
            Active,
            SpaceBundle::default(),
            ChildOf(main),
        ));
    }
    app.world_mut().spawn((
        SpaceId("fallback".to_string()),
        Name::new("fallback"),
        Order(1),
        SpaceBundle::default(),
        ChildOf(first_main),
    ));
    let webview = app.world_mut().spawn(WindowHost(second_window)).id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: SpaceDeleteRequest {
            space_id: "shared".to_string(),
        },
    });
    app.update();

    let views: Vec<(String, Entity, bool)> = app
        .world_mut()
        .query_filtered::<(&SpaceId, &ChildOf, Has<Active>), With<Space>>()
        .iter(app.world())
        .map(|(id, parent, active)| (id.0.clone(), parent.parent(), active))
        .collect();
    assert!(views.iter().all(|(id, _, _)| id != "shared"));
    assert_eq!(
        views
            .iter()
            .filter(|(id, _, active)| id == "fallback" && *active)
            .count(),
        2
    );
    assert!(
        views
            .iter()
            .any(|(id, parent, _)| id == "fallback" && *parent == first_main)
    );
    assert!(
        views
            .iter()
            .any(|(id, parent, _)| id == "fallback" && *parent == second_main)
    );
}

#[test]
fn rename_preserves_space_identity_and_tab_membership() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
        RenamePlugin,
        SpaceLifecyclePlugin,
    ));
    app.world_mut().spawn(PrimaryWindow);
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((
            Space,
            SpaceId("rename-src-test".to_string()),
            Name::new("rename-src-test"),
            Active,
            CurrentSpace,
            ChildOf(main),
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            SpaceId("rename-src-test".to_string()),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: Entity::PLACEHOLDER,
        payload: SpaceRenameRequest {
            space_id: "rename-src-test".to_string(),
            name: "Vmux Ai/Vmux".to_string(),
        },
    });
    app.update();

    assert_eq!(
        app.world().get::<SpaceId>(space).map(|s| s.0.clone()),
        Some("rename-src-test".to_string())
    );
    assert_eq!(
        app.world().get::<Name>(space).map(|n| n.to_string()),
        Some("Vmux Ai/Vmux".to_string())
    );
    assert_eq!(
        app.world().get::<SpaceId>(tab).map(|s| s.0.clone()),
        Some("rename-src-test".to_string())
    );
    assert!(app.world().get::<CurrentSpace>(space).is_some());
}
