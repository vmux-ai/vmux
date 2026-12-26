use super::*;
use crate::event::{TabCloseRequest, TabCreateRequest, TabDropPlacement, TabReorderRequest};
use crate::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use crate::window::Main as MainNode;
use crate::window::WindowHost;
use bevy::ecs::system::RunSystemOnce;
use bevy::reflect::{FromReflect, TypeRegistry, serde::TypedReflectDeserializer};
use bevy::window::{PrimaryWindow, Window};
use bevy_cef::prelude::HostWindow;
use serde::de::DeserializeSeed;
use vmux_ecs::{PageOpenRequest, UiEvent};
use vmux_feature::command::{CommandInvocation, CommandRuntimePlugin};
use vmux_flex::prelude::{Display, Node};

#[test]
fn tab_mcp_definition_dispatches_to_the_typed_request() {
    let definitions = (crate::Feature::MANIFEST.manifest())
        .commands
        .iter()
        .cloned()
        .map(vmux_feature::command::CommandDefinition::from)
        .collect::<Vec<_>>();
    let tools = definitions
        .iter()
        .filter_map(|definition| vmux_api::protocol::AgentCommandTool::try_from(definition).ok())
        .filter(|tool| {
            let invocation = CommandInvocation::new(Entity::PLACEHOLDER, &tool.name);
            OpenRequest::try_from(&invocation).is_ok()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        ["open_in_new_tab"],
    );
    let invocation = CommandInvocation::new(Entity::PLACEHOLDER, "open_in_new_tab")
        .with_arguments(serde_json::json!({"url": "https://vmux.ai"}));
    assert!(OpenRequest::try_from(&invocation).is_ok());
}

#[test]
fn tab_worktree_deserializes_legacy_metadata_without_checkout_dir() {
    let mut registry = TypeRegistry::default();
    registry.register::<TabWorktree>();
    let registration = registry.get(std::any::TypeId::of::<TabWorktree>()).unwrap();
    let mut deserializer = ron::de::Deserializer::from_str(
        r#"(
            repo_root: "/repo",
            branch: "vmux/task",
            base_ref: "main",
        )"#,
    )
    .unwrap();
    let reflected = TypedReflectDeserializer::new(registration, &registry)
        .deserialize(&mut deserializer)
        .unwrap();
    let metadata = TabWorktree::from_reflect(reflected.as_partial_reflect()).unwrap();

    assert_eq!(
        metadata,
        TabWorktree {
            repo_root: "/repo".into(),
            checkout_dir: String::new(),
            branch: "vmux/task".into(),
            base_ref: "main".into(),
        }
    );
}

#[test]
fn pick_after_close_prefers_right_then_left_neighbor() {
    let a = Entity::from_bits(1);
    let b = Entity::from_bits(2);
    let c = Entity::from_bits(3);
    let d = Entity::from_bits(4);
    let tabs = [a, b, c, d];

    assert_eq!(TabSiblings(&tabs).next_after_close(d), Some(c));
    assert_eq!(TabSiblings(&tabs).next_after_close(b), Some(c));
    assert_eq!(TabSiblings(&tabs).next_after_close(a), Some(b));
    assert_eq!(TabSiblings(&[a, b]).next_after_close(b), Some(a));
    assert_eq!(TabSiblings(&[a]).next_after_close(a), None);
}

#[test]
fn active_tab_siblings_are_parent_space_tabs() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    let space_a = app.world_mut().spawn(crate::space::Space).id();
    let space_b = app.world_mut().spawn(crate::space::Space).id();
    let a1 = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(space_a)))
        .id();
    let a2 = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(space_a)))
        .id();
    let b1 = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(space_b)))
        .id();
    let siblings = app
        .world_mut()
        .run_system_once(move |hierarchy: TabHierarchy| hierarchy.siblings(a1))
        .unwrap();
    assert_eq!(siblings.len(), 2);
    assert!(siblings.contains(&a1));
    assert!(siblings.contains(&a2));
    assert!(!siblings.contains(&b1));
}

fn order_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).add_systems(Update, order);
    app
}

#[test]
fn sync_tab_order_stamps_children_index() {
    let mut app = order_app();
    let main = app.world_mut().spawn(crate::space::Space).id();
    let a = app
        .world_mut()
        .spawn((
            Tab {
                name: "a".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();
    let b = app
        .world_mut()
        .spawn((
            Tab {
                name: "b".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();
    let c = app
        .world_mut()
        .spawn((
            Tab {
                name: "c".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();

    app.update();

    assert_eq!(app.world().get::<Order>(a), Some(&Order(0)));
    assert_eq!(app.world().get::<Order>(b), Some(&Order(1)));
    assert_eq!(app.world().get::<Order>(c), Some(&Order(2)));
}

#[test]
fn sync_tab_order_updates_after_reorder() {
    let mut app = order_app();
    let main = app.world_mut().spawn(crate::space::Space).id();
    let a = app
        .world_mut()
        .spawn((
            Tab {
                name: "a".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();
    let b = app
        .world_mut()
        .spawn((
            Tab {
                name: "b".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();
    let c = app
        .world_mut()
        .spawn((
            Tab {
                name: "c".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();

    app.update();

    for e in [a, b, c] {
        app.world_mut().entity_mut(e).remove::<ChildOf>();
    }
    for e in [c, a, b] {
        app.world_mut().entity_mut(e).insert(ChildOf(main));
    }

    app.update();

    assert_eq!(app.world().get::<Order>(c), Some(&Order(0)));
    assert_eq!(app.world().get::<Order>(a), Some(&Order(1)));
    assert_eq!(app.world().get::<Order>(b), Some(&Order(2)));
}

fn test_settings() -> LayoutSettings {
    LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 0.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    }
}

#[derive(Resource, Default)]
struct CollectedSpawns(Vec<PageOpenRequest>);

#[derive(Resource, Default)]
struct ClosedTabs(usize);

fn record_closed(_trigger: On<TabClosed>, mut closed: ResMut<ClosedTabs>) {
    closed.0 += 1;
}

fn collect_spawn_requests(
    mut reader: MessageReader<PageOpenRequest>,
    mut collected: ResMut<CollectedSpawns>,
) {
    for req in reader.read() {
        collected.0.push(req.clone());
    }
}

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::window::LayoutSpawnPlugin))
        .add_message::<OpenRequest>()
        .add_message::<CreateRequest>()
        .add_message::<CloseRequest>()
        .add_message::<FocusRequest>()
        .add_message::<MoveRequest>()
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<vmux_ecs::NewTabRequest>()
        .add_message::<CloseTabRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .init_resource::<CollectedSpawns>()
        .add_systems(
            Update,
            (open, create, close, focus, shift, new)
                .chain()
                .before(crate::window::TabLayoutSpawnSet),
        )
        .add_systems(
            Update,
            collect_spawn_requests.after(crate::window::TabLayoutSpawnSet),
        );
    app.world_mut().spawn(test_settings());
    app
}

fn build_main_and_tab(app: &mut App, startup_url: &str) -> Entity {
    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active));
    let main = app.world_mut().spawn(MainNode).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active, ChildOf(main)))
        .id();
    app.world_mut().entity_mut(space).insert((
        crate::space::EffectiveStartupDir(Some(std::env::current_dir().unwrap())),
        vmux_ecs::EffectiveStartupUrl(startup_url.to_string()),
    ));
    app.world_mut().spawn((
        Tab {
            name: "Tab 1".into(),
            startup_dir: None,
        },
        LastActivatedAt::now(),
        ChildOf(space),
    ));
    main
}

#[test]
fn open_in_new_tab_explicit_url_spawns_new_tab_with_url() {
    let mut app = build_app();
    build_main_and_tab(&mut app, "");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("https://example.com".into()),
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    assert_eq!(collected.0.len(), 1, "expected one spawn request");
    assert_eq!(collected.0[0].url, "https://example.com");

    let tab_count = app.world_mut().query::<&Tab>().iter(app.world()).count();
    assert_eq!(tab_count, 2, "expected two tabs after InNewTab");
}

#[test]
fn a_new_tab_carries_its_pending_prompt_onto_the_stack() {
    let mut app = build_app();
    build_main_and_tab(&mut app, "");

    app.world_mut()
        .resource_mut::<Messages<vmux_ecs::NewTabRequest>>()
        .write(vmux_ecs::NewTabRequest {
            url: "vmux://sessions/codex/cli".to_string(),
            pending_prompt: Some("continue from my phone".to_string()),
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    assert_eq!(collected.0[0].url, "vmux://sessions/codex/cli");
    let prompts = app
        .world_mut()
        .query::<&vmux_ecs::PendingPrompt>()
        .iter(app.world())
        .map(|prompt| prompt.0.clone())
        .collect::<Vec<_>>();
    assert_eq!(prompts, vec!["continue from my phone"]);
    assert_eq!(app.world_mut().query::<&Tab>().iter(app.world()).count(), 2);
}

#[test]
fn open_in_new_tab_none_url_falls_back_to_startup() {
    let mut app = build_app();
    build_main_and_tab(&mut app, "https://startup.test");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest { url: None });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    assert_eq!(collected.0.len(), 1, "expected one spawn request");
    assert_eq!(collected.0[0].url, "https://startup.test");
}

#[test]
fn open_in_new_tab_none_url_opens_the_start_page() {
    let mut app = build_app();
    build_main_and_tab(&mut app, "vmux://start/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest { url: None });

    app.update();

    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        opened.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(),
        ["vmux://start/"]
    );
}

#[test]
fn new_tab_without_configured_startup_dir_does_not_inherit_active_tab_workspace() {
    let mut app = build_app();
    let main = build_main_and_tab(&mut app, "");
    let space = app
        .world()
        .get::<Children>(main)
        .and_then(|children| children.iter().next())
        .unwrap();
    app.world_mut()
        .entity_mut(space)
        .insert(crate::space::EffectiveStartupDir(None));
    let existing_tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .single(app.world())
        .unwrap();
    let existing_dir = std::env::current_dir().unwrap();
    app.world_mut().entity_mut(existing_tab).insert((
        Tab {
            name: "vmux".into(),
            startup_dir: Some(existing_dir.to_string_lossy().into_owned()),
        },
        TabWorkspace {
            project_dir: existing_dir.to_string_lossy().into_owned(),
        },
        TabDirDecided,
    ));

    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write(CreateRequest);

    app.update();

    let tabs: Vec<_> = app
        .world_mut()
        .query::<(Entity, &Tab)>()
        .iter(app.world())
        .collect();
    assert_eq!(tabs.len(), 2);
    let (new_tab_entity, new_tab) = tabs.iter().find(|(_, tab)| tab.name == "Tab 2").unwrap();
    assert_eq!(new_tab.startup_dir, None);
    assert!(app.world().get::<TabWorkspace>(*new_tab_entity).is_none());
    assert!(app.world().get::<TabDirDecided>(*new_tab_entity).is_none());
}

#[test]
fn new_tab_uses_only_configured_startup_dir() {
    let mut app = build_app();
    let main = build_main_and_tab(&mut app, "");
    let space = app
        .world()
        .get::<Children>(main)
        .and_then(|children| children.iter().next())
        .unwrap();
    let configured = vmux_test::TestTempDir::new("vmux-layout-tab").unwrap();
    app.world_mut()
        .entity_mut(space)
        .insert(crate::space::EffectiveStartupDir(Some(
            configured.path().to_path_buf(),
        )));

    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write(CreateRequest);

    app.update();

    let tabs: Vec<_> = app.world_mut().query::<&Tab>().iter(app.world()).collect();
    let new_tab = tabs.iter().find(|tab| tab.name == "Tab 2").unwrap();
    assert_eq!(
        new_tab.startup_dir.as_deref(),
        Some(
            configured
                .path()
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .as_ref()
        )
    );
}

#[test]
fn new_tab_becomes_active_in_single_update() {
    let mut app = build_app();
    app.add_plugins((crate::space::SpaceLayoutPlugin, crate::stack::StackPlugin));
    build_main_and_tab(&mut app, "");
    let old_tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .single(app.world())
        .expect("initial tab");
    app.world_mut().entity_mut(old_tab).insert(vmux_ecs::Active);
    let old_pane = app
        .world_mut()
        .spawn((crate::pane::Pane, LastActivatedAt(1), ChildOf(old_tab)))
        .id();
    let old_stack = app
        .world_mut()
        .spawn((
            crate::stack::Stack::bundle(),
            LastActivatedAt(1),
            ChildOf(old_pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest { url: None });

    app.update();

    let new_tab = app
        .world_mut()
        .query_filtered::<Entity, (With<Tab>, With<vmux_ecs::Active>)>()
        .single(app.world())
        .expect("one active tab");
    assert_ne!(new_tab, old_tab);
    let focused = {
        let world = app.world_mut();
        let mut query = world.query_filtered::<
            &crate::active_pane::ActiveStack,
            With<crate::active_pane::ProfileId>,
        >();
        *query.single(world).unwrap()
    };
    assert_eq!(focused.tab, Some(new_tab));
    assert!(focused.pane.is_some_and(|pane| pane != old_pane));
    assert!(focused.stack.is_some_and(|stack| stack != old_stack));
}

#[test]
fn new_tab_parents_under_active_space_container() {
    let mut app = build_app();
    let window = app.world_mut().spawn(PrimaryWindow).id();
    let main = app.world_mut().spawn(MainNode).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active, ChildOf(main)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir: Some(std::env::current_dir().unwrap()),
            content: TabLayoutSpawnContent::startup_url_or_prompt(),
            clear_pending_stack: false,
            focus: true,
            retire_tab: None,
        });

    app.update();

    let tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .iter(app.world())
        .next()
        .expect("tab spawned");
    assert_eq!(
        app.world().get::<ChildOf>(tab).map(|c| c.parent()),
        Some(space)
    );
    assert!(app.world().get::<crate::space::SpaceId>(tab).is_none());
}

fn command_test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandRuntimePlugin,
    ));
    app
}

#[test]
fn tabs_close_event_emits_tab_closed() {
    let mut app = command_test_app();
    app.add_plugins((TabPlugin, crate::archive::ArchivePlugin))
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .add_message::<TabLayoutSpawnRequest>()
        .init_resource::<ClosedTabs>()
        .add_observer(record_closed);

    let webview = app.world_mut().spawn_empty().id();
    let main = app.world_mut().spawn(MainNode).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Tab 1".into(),
                startup_dir: None,
            },
            LastActivatedAt::now(),
            ChildOf(main),
        ))
        .id();
    let other_tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Tab 2".into(),
                startup_dir: None,
            },
            LastActivatedAt(1),
            ChildOf(main),
        ))
        .id();
    app.world_mut().spawn(PrimaryWindow);

    app.world_mut().trigger(UiEvent::<TabCloseRequest> {
        page: webview,
        payload: TabCloseRequest {
            tab_id: Some(tab.to_bits().to_string()),
        },
    });
    app.update();

    assert!(app.world().get_entity(tab).is_err());
    assert!(app.world().get_entity(other_tab).is_ok());
    assert_eq!(app.world().resource::<ClosedTabs>().0, 1);
}

#[test]
fn tabs_close_event_without_target_does_not_emit_tab_closed() {
    let mut app = command_test_app();
    app.add_plugins(TabPlugin)
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .add_message::<TabLayoutSpawnRequest>()
        .init_resource::<ClosedTabs>()
        .add_observer(record_closed);
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().spawn(PrimaryWindow);

    app.world_mut().trigger(UiEvent::<TabCloseRequest> {
        page: webview,
        payload: TabCloseRequest { tab_id: None },
    });
    app.update();

    assert_eq!(app.world().resource::<ClosedTabs>().0, 0);
}

#[test]
fn stale_explicit_tab_close_does_not_close_the_active_tab() {
    let mut app = command_test_app();
    app.add_plugins((TabPlugin, crate::archive::ArchivePlugin))
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .add_message::<TabLayoutSpawnRequest>()
        .init_resource::<ClosedTabs>()
        .add_observer(record_closed);
    let webview = app.world_mut().spawn_empty().id();
    let main = app.world_mut().spawn(MainNode).id();
    let active = app
        .world_mut()
        .spawn((
            Tab::bundle(),
            LastActivatedAt(2),
            vmux_ecs::Active,
            ChildOf(main),
        ))
        .id();
    let other = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(main)))
        .id();
    app.world_mut().spawn(PrimaryWindow);

    app.world_mut().trigger(UiEvent::<TabCloseRequest> {
        page: webview,
        payload: TabCloseRequest {
            tab_id: Some(Entity::PLACEHOLDER.to_bits().to_string()),
        },
    });
    app.update();

    assert!(app.world().get_entity(active).is_ok());
    assert!(app.world().get_entity(other).is_ok());
    assert_eq!(app.world().resource::<ClosedTabs>().0, 0);
}

#[test]
fn tab_create_event_targets_its_origin_window_space() {
    let mut app = command_test_app();
    app.add_plugins(TabPlugin)
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .add_message::<TabLayoutSpawnRequest>();
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    let first_root = app
        .world_mut()
        .spawn((HostWindow(first_window), WindowHost(first_window)))
        .id();
    let second_root = app
        .world_mut()
        .spawn((HostWindow(second_window), WindowHost(second_window)))
        .id();
    let first_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            crate::space::EffectiveStartupDir(None),
            vmux_ecs::EffectiveStartupUrl("vmux://start/".to_string()),
            ChildOf(first_root),
        ))
        .id();
    let second_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            crate::space::EffectiveStartupDir(None),
            vmux_ecs::EffectiveStartupUrl("vmux://projects/".to_string()),
            ChildOf(second_root),
        ))
        .id();
    app.world_mut()
        .spawn((Tab::bundle(), vmux_ecs::Active, ChildOf(first_space)));
    app.world_mut()
        .spawn((Tab::bundle(), vmux_ecs::Active, ChildOf(second_space)));
    let origin = app.world_mut().spawn(ChildOf(second_root)).id();

    app.world_mut().trigger(UiEvent::<TabCreateRequest> {
        page: origin,
        payload: TabCreateRequest,
    });
    app.update();

    let requests = app
        .world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].space, second_space);
    assert_eq!(requests[0].primary_window, second_window);
    assert_eq!(requests[0].content.url.as_deref(), Some("vmux://projects/"));
}

#[test]
fn tabs_reorder_event_moves_the_source_to_the_requested_index() {
    let mut app = command_test_app();
    app.add_plugins(TabPlugin)
        .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
        .add_message::<TabLayoutSpawnRequest>();
    let webview = app.world_mut().spawn_empty().id();
    let space = app.world_mut().spawn(crate::space::Space).id();
    let first = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let second = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(2), ChildOf(space)))
        .id();
    let third = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(3), ChildOf(space)))
        .id();

    app.world_mut().trigger(UiEvent::<TabReorderRequest> {
        page: webview,
        payload: TabReorderRequest {
            tab_id: first.to_bits().to_string(),
            target_tab_id: third.to_bits().to_string(),
            drop_placement: TabDropPlacement::After,
        },
    });
    app.update();

    assert_eq!(
        app.world()
            .get::<Children>(space)
            .unwrap()
            .iter()
            .collect::<Vec<_>>(),
        [second, third, first]
    );
}

#[test]
fn closing_active_rightmost_tab_activates_left_neighbor_not_first() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::space::SpaceLayoutPlugin,
        crate::archive::ArchivePlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<TabLayoutSpawnRequest>()
    .add_message::<vmux_ecs::NewTabRequest>()
    .add_systems(Update, close.in_set(TabCommandSet));

    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active));
    let main = app.world_mut().spawn(MainNode).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active, ChildOf(main)))
        .id();
    let a = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let c = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(3), ChildOf(space)))
        .id();
    let d = app
        .world_mut()
        .spawn((
            Tab::bundle(),
            LastActivatedAt(4),
            vmux_ecs::Active,
            ChildOf(space),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();
    app.update();

    assert!(
        app.world().get_entity(d).is_err(),
        "the active rightmost tab must be closed"
    );
    assert!(
        app.world().entity(c).contains::<vmux_ecs::Active>(),
        "left neighbor must become active after closing the rightmost active tab"
    );
    assert!(
        !app.world().entity(a).contains::<vmux_ecs::Active>(),
        "closing the rightmost tab must not jump to the first tab"
    );
}

#[test]
fn page_close_command_on_active_rightmost_activates_left_neighbor() {
    let mut app = command_test_app();
    app.add_plugins((
        TabInputPlugin,
        crate::archive::ArchivePlugin,
        crate::active::ActivePlugin,
    ))
    .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
    .add_message::<TabLayoutSpawnRequest>()
    .add_message::<CloseTabRequest>();

    let webview = app.world_mut().spawn_empty().id();
    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active));
    let main = app.world_mut().spawn(MainNode).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active, ChildOf(main)))
        .id();
    let a = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let c = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(3), ChildOf(space)))
        .id();
    let d = app
        .world_mut()
        .spawn((
            Tab::bundle(),
            LastActivatedAt(4),
            vmux_ecs::Active,
            ChildOf(space),
        ))
        .id();

    app.world_mut().trigger(UiEvent::<TabCloseRequest> {
        page: webview,
        payload: TabCloseRequest {
            tab_id: Some(d.to_bits().to_string()),
        },
    });
    app.update();

    assert!(app.world().get_entity(d).is_err(), "active tab closed");
    assert!(
        app.world().entity(c).contains::<vmux_ecs::Active>(),
        "left neighbor must be active via the page close observer"
    );
    assert!(
        !app.world().entity(a).contains::<vmux_ecs::Active>(),
        "must not jump to first tab"
    );
}

#[test]
fn tab_next_activates_and_reveals_target_in_a_single_update() {
    let mut app = command_test_app();
    app.add_plugins((
        crate::host::command::LayoutRequestPlugin,
        crate::space::SpaceLayoutPlugin,
        TabPlugin,
        crate::presentation::PresentationPlugin,
    ))
    .init_resource::<bevy_cef::prelude::BinIpcEventRawBuffer>()
    .add_message::<TabLayoutSpawnRequest>()
    .add_message::<PageOpenRequest>();

    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active));
    let main = app.world_mut().spawn(MainNode).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active, ChildOf(main)))
        .id();
    let tab_a = app
        .world_mut()
        .spawn((
            Tab::bundle(),
            LastActivatedAt(2),
            vmux_ecs::Active,
            ChildOf(space),
        ))
        .id();
    let tab_b = app
        .world_mut()
        .spawn((Tab::bundle(), LastActivatedAt(1), ChildOf(space)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest::sibling(SiblingDirection::Next));

    app.update();

    assert!(
        app.world().entity(tab_b).contains::<vmux_ecs::Active>(),
        "target tab must become Active in the same update as the switch command"
    );
    assert_eq!(
        app.world().get::<Node>(tab_b).unwrap().display,
        Display::Flex,
        "target tab must be revealed in the same update (no one-frame lag)"
    );
    assert_eq!(
        app.world().get::<Node>(tab_a).unwrap().display,
        Display::None,
        "previously active tab must hide in the same update"
    );
}

#[test]
fn tab_select_mru_toggles_previous_active_tab_and_index_nine_ten_select_tabs() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::active::ActivePlugin,
        crate::tab::TabPlugin,
    ))
    .add_message::<TabLayoutSpawnRequest>();
    let space = app
        .world_mut()
        .spawn((
            crate::space::SpaceBundle::default(),
            crate::space::CurrentSpace,
        ))
        .id();
    let tabs: Vec<Entity> = (0..10)
        .map(|idx| {
            app.world_mut()
                .spawn((
                    Tab::bundle(),
                    LastActivatedAt(if idx == 0 { 10 } else { 1 }),
                    ChildOf(space),
                ))
                .id()
        })
        .collect();
    app.update();

    app.world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest {
            kind: TabFocus::Index,
            index: Some(8),
        });
    app.update();
    assert!(app.world().entity(tabs[8]).contains::<vmux_ecs::Active>());

    app.world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest {
            kind: TabFocus::Index,
            index: Some(9),
        });
    app.update();
    assert!(app.world().entity(tabs[9]).contains::<vmux_ecs::Active>());

    app.world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest {
            kind: TabFocus::Mru,
            index: None,
        });
    app.update();
    assert!(app.world().entity(tabs[8]).contains::<vmux_ecs::Active>());
}
