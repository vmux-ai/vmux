use super::*;
use crate::{Header, cef::LayoutCef, pane::Pane, stack::Stack};
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemState;
use bevy_window::Monitor;
use vmux_ecs::{EffectiveStartupUrl, PageOpenRequest};

#[derive(Resource, Default)]
struct SizingWrites(usize);

fn track_sizing_changes(
    changed: Query<(), (With<VmuxWindow>, Changed<Transform>)>,
    mut writes: ResMut<SizingWrites>,
) {
    writes.0 += changed.iter().count();
}

struct WindowSizing {
    app: App,
    first: Entity,
    second: Entity,
}

impl WindowSizing {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            WindowLayoutPlugin,
        ))
        .init_resource::<SizingWrites>()
        .add_systems(Last, track_sizing_changes);
        app.world_mut().spawn(test_settings(8.0));
        let first = app
            .world_mut()
            .spawn(Window {
                resolution: (1200, 800).into(),
                ..Default::default()
            })
            .id();
        let second = app
            .world_mut()
            .spawn(Window {
                resolution: (800, 600).into(),
                ..Default::default()
            })
            .id();
        app.update();
        Self { app, first, second }
    }

    fn root(&mut self, window: Entity) -> Entity {
        let world = self.app.world_mut();
        for (entity, host) in world
            .query_filtered::<(Entity, &HostWindow), With<VmuxWindow>>()
            .iter(world)
        {
            if host.0 == window {
                return entity;
            }
        }
        panic!("missing layout root for {window:?}");
    }

    fn writes(&self) -> usize {
        self.app.world().resource::<SizingWrites>().0
    }
}

#[test]
fn late_and_rebound_layout_roots_follow_their_current_window_without_idle_writes() {
    let mut windows = WindowSizing::new();
    let first = windows.root(windows.first);
    let second = windows.root(windows.second);
    let initial = windows.writes();
    windows.app.update();
    windows.app.update();
    assert_eq!(windows.writes(), initial);

    let late = windows
        .app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(windows.first),
            Transform::default(),
            Node::default(),
        ))
        .id();
    windows.app.update();
    assert_eq!(
        windows.app.world().get::<Transform>(late).unwrap().scale,
        Vec3::new(12.0, 8.0, 1.0)
    );
    assert_eq!(
        windows
            .app
            .world()
            .get::<Transform>(late)
            .unwrap()
            .translation,
        Vec3::new(0.0, 4.0, 0.0)
    );
    assert_eq!(windows.writes(), initial + 1);

    windows
        .app
        .world_mut()
        .entity_mut(late)
        .insert(HostWindow(windows.second));
    windows.app.update();
    assert_eq!(
        windows.app.world().get::<Transform>(late).unwrap().scale,
        Vec3::new(8.0, 6.0, 1.0)
    );
    assert_eq!(
        windows
            .app
            .world()
            .get::<Transform>(late)
            .unwrap()
            .translation,
        Vec3::new(0.0, 3.0, 0.0)
    );

    windows
        .app
        .world_mut()
        .get_mut::<Window>(windows.first)
        .unwrap()
        .resolution
        .set(1400.0, 900.0);
    windows.app.update();
    assert_eq!(
        windows.app.world().get::<Transform>(first).unwrap().scale,
        Vec3::new(14.0, 9.0, 1.0)
    );
    assert_eq!(
        windows
            .app
            .world()
            .get::<Transform>(first)
            .unwrap()
            .translation,
        Vec3::new(0.0, 4.5, 0.0)
    );
    for root in [second, late] {
        assert_eq!(
            windows.app.world().get::<Transform>(root).unwrap().scale,
            Vec3::new(8.0, 6.0, 1.0)
        );
    }
}

#[test]
fn scaffold_builds_tab_pane_stack_under_space() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ));
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            EffectiveStartupUrl("vmux://terminal/".into()),
        ))
        .id();
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(TabLayoutSpawnRequest {
        space,
        primary_window: window,
        name: None,
        startup_dir: None,
        content: TabLayoutSpawnContent::startup_url_or_prompt(),
        clear_pending_stack: false,
        focus: true,
        retire_tab: None,
    });
    app.update();
    let tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .single(app.world())
        .unwrap();
    let pane = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<crate::pane::PaneSplit>)>()
        .single(app.world())
        .unwrap();
    let stack = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .single(app.world())
        .unwrap();
    assert_eq!(app.world().get::<ChildOf>(tab).unwrap().get(), space);
    assert_eq!(app.world().get::<ChildOf>(stack).unwrap().get(), pane);
}

static HOME_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct HomeEnvGuard {
    _guard: std::sync::MutexGuard<'static, ()>,
    old_home: Option<std::ffi::OsString>,
}

impl HomeEnvGuard {
    fn use_temp_home(name: &str) -> Self {
        let guard = HOME_ENV_LOCK.lock().expect("home env lock");
        let old_home = std::env::var_os("HOME");
        let home = std::env::temp_dir().join(format!("vmux-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("create temp home");
        unsafe {
            std::env::set_var("HOME", &home);
        }
        Self {
            _guard: guard,
            old_home,
        }
    }
}

impl Drop for HomeEnvGuard {
    fn drop(&mut self) {
        unsafe {
            if let Some(home) = &self.old_home {
                std::env::set_var("HOME", home);
            } else {
                std::env::remove_var("HOME");
            }
        }
    }
}

fn test_settings(gap: f32) -> LayoutSettings {
    LayoutSettings {
        radius: 0.0,
        window: crate::settings::WindowSettings { padding: 0.0 },
        pane: crate::settings::PaneSettings {
            gap,
            ..Default::default()
        },
        side_sheet: crate::settings::SideSheetSettings::default(),
        focus_ring: crate::settings::FocusRingSettings::default(),
    }
}

fn setup_window_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        WindowShellPlugin,
    ))
    .init_resource::<Assets<WindowMaterial>>()
    .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn(test_settings(8.0));
    app.world_mut().spawn((
        Window {
            resolution: (1200, 800).into(),
            ..Default::default()
        },
        PrimaryWindow,
    ));
    app
}

#[test]
fn header_lives_in_main_column_above_main() {
    let mut app = setup_window_app();
    app.update();

    let header = app
        .world_mut()
        .query_filtered::<Entity, With<Header>>()
        .single(app.world())
        .expect("header");
    let main_col = app
        .world_mut()
        .query_filtered::<Entity, With<MainColumn>>()
        .single(app.world())
        .expect("main column");
    let parent = app
        .world()
        .get::<ChildOf>(header)
        .map(Relationship::get)
        .expect("header parent");

    assert_eq!(parent, main_col);
}

#[test]
fn setup_spawns_one_window_surface() {
    let mut app = setup_window_app();
    app.update();

    let count = app
        .world_mut()
        .query_filtered::<Entity, With<VmuxWindow>>()
        .iter(app.world())
        .count();

    assert_eq!(count, 1);
}

#[test]
fn setup_spawns_one_layout_root_per_native_window() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        WindowShellPlugin,
    ))
    .init_resource::<Assets<WindowMaterial>>()
    .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn(test_settings(8.0));
    let first = app.world_mut().spawn(Window::default()).id();
    let second = app.world_mut().spawn(Window::default()).id();

    app.update();

    let hosts = app
        .world_mut()
        .query_filtered::<(&HostWindow, &FlexViewport), With<VmuxWindow>>()
        .iter(app.world())
        .map(|(host, viewport)| (host.0, viewport.0))
        .collect::<std::collections::HashSet<_>>();
    let expected: std::collections::HashSet<_> =
        [(first, first), (second, second)].into_iter().collect();
    assert_eq!(hosts, expected);
}

#[test]
fn a_new_window_gets_its_own_space_and_tab_request() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        WindowShellPlugin,
    ))
    .init_resource::<Assets<WindowMaterial>>()
    .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn(test_settings(8.0));
    let window = app
        .world_mut()
        .spawn((Window::default(), NewWindowWorkspace::default()))
        .id();

    app.update();

    let space = app
        .world_mut()
        .query_filtered::<Entity, With<crate::space::Space>>()
        .single(app.world())
        .expect("space");
    let request = app
        .world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .drain()
        .next()
        .expect("tab request");
    assert_eq!(request.space, space);
    assert_eq!(request.primary_window, window);
}

#[test]
fn a_new_window_inherits_its_source_space_settings() {
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        WindowShellPlugin,
    ))
    .init_resource::<Assets<WindowMaterial>>()
    .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn(test_settings(8.0));
    let source_window = app.world_mut().spawn(Window::default()).id();
    let source_root = app
        .world_mut()
        .spawn((VmuxWindow, HostWindow(source_window)))
        .id();
    let source_main = app.world_mut().spawn((Main, ChildOf(source_root))).id();
    let source_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::SpaceId("source".to_string()),
            crate::space::EffectiveStartupDir(Some(startup_dir.path().to_path_buf())),
            EffectiveStartupUrl("vmux://projects/source".to_string()),
            crate::side_sheet::SideSheetSectionsExpanded {
                projects: true,
                bookmarks: false,
                knowledge: true,
                tools: false,
            },
            ChildOf(source_main),
        ))
        .id();
    let target_window = app
        .world_mut()
        .spawn((
            Window::default(),
            NewWindowWorkspace::from_space(Some(source_space)),
        ))
        .id();

    app.update();

    let target_space = app
        .world_mut()
        .query_filtered::<(Entity, &crate::space::SpaceId), With<crate::space::Space>>()
        .iter(app.world())
        .find(|(_, id)| id.0 != "source")
        .map(|(entity, _)| entity)
        .expect("target space");
    assert_eq!(
        app.world()
            .get::<crate::space::EffectiveStartupDir>(target_space)
            .unwrap()
            .0
            .as_deref(),
        Some(startup_dir.path())
    );
    assert_eq!(
        app.world()
            .get::<EffectiveStartupUrl>(target_space)
            .unwrap()
            .0,
        "vmux://projects/source"
    );
    assert!(
        app.world()
            .get::<crate::side_sheet::SideSheetSectionsExpanded>(target_space)
            .unwrap()
            .projects
    );
    let request = app
        .world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .drain()
        .next()
        .expect("tab request");
    assert_eq!(request.primary_window, target_window);
    assert_eq!(request.startup_dir.as_deref(), Some(startup_dir.path()));
    assert_eq!(
        request.content.url.as_deref(),
        Some("vmux://projects/source")
    );
}

#[test]
fn window_scope_rejects_unowned_and_foreign_entities() {
    let mut app = App::new();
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
            ChildOf(first_root),
        ))
        .id();
    let second_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            ChildOf(second_root),
        ))
        .id();
    let origin = app.world_mut().spawn(ChildOf(first_root)).id();
    let local = app.world_mut().spawn(ChildOf(first_space)).id();
    let foreign = app.world_mut().spawn(ChildOf(second_space)).id();
    let detached_origin = app.world_mut().spawn_empty().id();
    let detached_candidate = app.world_mut().spawn_empty().id();

    let result = {
        let world = app.world_mut();
        let mut state = SystemState::<WindowScope>::new(world);
        let scope = state.get(world).unwrap();
        (
            scope.contains(origin, local),
            scope.contains(origin, foreign),
            scope.contains(detached_origin, detached_candidate),
            scope.current_space(origin),
        )
    };

    assert_eq!(result, (true, false, false, Some(first_space)));
}

#[test]
fn setup_window_gap_matches_header_layout_gap() {
    let mut app = setup_window_app();
    app.update();

    let root = app
        .world_mut()
        .query_filtered::<Entity, With<VmuxWindow>>()
        .single(app.world())
        .expect("window root");
    let node = app.world().get::<Node>(root).expect("window node");

    assert_eq!(node.column_gap, Val::Px(crate::event::SIDE_SHEET_GAP_PX));
}

#[test]
fn pane_gap_is_scoped_to_each_window() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, gap);
    let first_window = app.world_mut().spawn_empty().id();
    let second_window = app.world_mut().spawn_empty().id();
    let first_root = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(first_window),
            WindowHost(first_window),
        ))
        .id();
    let second_root = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(second_window),
            WindowHost(second_window),
        ))
        .id();
    let first_column = app
        .world_mut()
        .spawn((MainColumn, Node::default(), ChildOf(first_root)))
        .id();
    let second_column = app
        .world_mut()
        .spawn((MainColumn, Node::default(), ChildOf(second_root)))
        .id();
    let first_tab = app
        .world_mut()
        .spawn((Tab::default(), Active, ChildOf(first_root)))
        .id();
    let second_tab = app
        .world_mut()
        .spawn((Tab::default(), Active, ChildOf(second_root)))
        .id();
    app.world_mut().spawn((Pane, ChildOf(first_tab)));
    app.world_mut().spawn((Pane, ChildOf(first_tab)));
    app.world_mut().spawn((Pane, ChildOf(second_tab)));

    app.update();

    assert_eq!(
        app.world().get::<Node>(first_column).unwrap().row_gap,
        Val::Px(crate::event::PANE_GAP_PX)
    );
    assert_eq!(
        app.world().get::<Node>(second_column).unwrap().row_gap,
        Val::Px(0.0)
    );
}

#[test]
fn layout_shell_never_asks_cef_for_a_browser() {
    let mut app = setup_window_app();
    app.update();

    let layout_shell = app
        .world_mut()
        .query_filtered::<Entity, With<LayoutCef>>()
        .single(app.world())
        .expect("layout shell");

    assert!(app.world().get::<WebviewSource>(layout_shell).is_none());
    assert!(
        app.world()
            .get::<ResolvedWebviewUri>(layout_shell)
            .is_none()
    );
}

#[test]
fn default_tab_opens_the_start_page() {
    let _home = HomeEnvGuard::use_temp_home("default-tab");
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_systems(Update, request_default.before(TabLayoutSpawnSet));
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: crate::settings::WindowSettings { padding: 0.0 },
        pane: crate::settings::PaneSettings::default(),
        side_sheet: crate::settings::SideSheetSettings::default(),
        focus_ring: crate::settings::FocusRingSettings::default(),
    });

    app.world_mut().spawn(PrimaryWindow);
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut().entity_mut(space).insert((
        crate::space::EffectiveStartupDir(Some(startup_dir.path().to_path_buf())),
        EffectiveStartupUrl("vmux://start/".to_string()),
    ));

    app.update();

    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        opened.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(),
        ["vmux://start/"],
        "a tab with nothing configured still opens a page rather than staging an empty stack"
    );
}

#[test]
fn default_tab_stores_workspace_directory() {
    let _home = HomeEnvGuard::use_temp_home("default-tab-workspace");
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_systems(Update, request_default.before(TabLayoutSpawnSet));
    app.world_mut().spawn(test_settings(0.0));

    app.world_mut().spawn(PrimaryWindow);
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut()
        .entity_mut(space)
        .insert(crate::space::EffectiveStartupDir(Some(
            startup_dir.path().to_path_buf(),
        )));

    app.update();

    let tab = app.world_mut().query::<&Tab>().single(app.world()).unwrap();
    assert_eq!(
        tab.startup_dir.as_deref(),
        startup_dir.path().canonicalize().unwrap().to_str()
    );
}

#[test]
fn default_tab_without_configured_startup_dir_has_no_workspace() {
    let _home = HomeEnvGuard::use_temp_home("default-tab-no-workspace");
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_systems(Update, request_default.before(TabLayoutSpawnSet));
    app.world_mut().spawn(test_settings(0.0));

    app.world_mut().spawn(PrimaryWindow);
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut()
        .entity_mut(space)
        .insert(crate::space::EffectiveStartupDir(None));

    app.update();

    let tab = app.world_mut().query::<&Tab>().single(app.world()).unwrap();
    assert_eq!(tab.startup_dir, None);
}

#[test]
fn tab_request_with_missing_startup_dir_spawns_without_workspace() {
    let root = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>();
    app.world_mut().spawn(test_settings(0.0));
    let window = app.world_mut().spawn(PrimaryWindow).id();
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .write(TabLayoutSpawnRequest {
            space,
            primary_window: window,
            name: None,
            startup_dir: Some(root.path().join("missing")),
            content: TabLayoutSpawnContent::startup_url_or_prompt(),
            clear_pending_stack: false,
            focus: true,
            retire_tab: None,
        });

    app.update();

    let tab = app.world_mut().query::<&Tab>().single(app.world()).unwrap();
    assert_eq!(tab.startup_dir, None);
}

#[test]
fn tab_request_keeps_space_active_when_request_was_created() {
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>();
    app.world_mut().spawn(test_settings(0.0));
    let window = app.world_mut().spawn(PrimaryWindow).id();
    let main = app.world_mut().spawn(Main).id();
    let requested_space = app
        .world_mut()
        .spawn((crate::space::Space, Active, ChildOf(main)))
        .id();
    let later_space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .write(TabLayoutSpawnRequest {
            space: requested_space,
            primary_window: window,
            name: None,
            startup_dir: Some(startup_dir.path().to_path_buf()),
            content: TabLayoutSpawnContent::startup_url_or_prompt(),
            clear_pending_stack: false,
            focus: true,
            retire_tab: None,
        });
    app.world_mut()
        .entity_mut(requested_space)
        .remove::<Active>();
    app.world_mut().entity_mut(later_space).insert(Active);

    app.update();

    let tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .single(app.world())
        .unwrap();
    assert_eq!(
        app.world()
            .get::<ChildOf>(tab)
            .map(|parent| parent.parent()),
        Some(requested_space)
    );
}

#[test]
fn cold_start_seeds_exactly_one_default_tab() {
    let _home = HomeEnvGuard::use_temp_home("cold-start-one-tab");
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_systems(Startup, request_default);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: crate::settings::WindowSettings { padding: 0.0 },
        pane: crate::settings::PaneSettings::default(),
        side_sheet: crate::settings::SideSheetSettings::default(),
        focus_ring: crate::settings::FocusRingSettings::default(),
    });

    app.world_mut().spawn(PrimaryWindow);
    let main = app.world_mut().spawn(Main).id();
    let space = app
        .world_mut()
        .spawn((crate::space::Space, ChildOf(main)))
        .id();
    app.world_mut().entity_mut(space).insert((
        crate::space::EffectiveStartupDir(Some(startup_dir.path().to_path_buf())),
        EffectiveStartupUrl("vmux://sessions/vibe/".to_string()),
    ));

    app.update();

    let mut tabs = app.world_mut().query_filtered::<Entity, With<Tab>>();
    assert_eq!(
        tabs.iter(app.world()).count(),
        1,
        "cold start must seed exactly one default tab; the Startup-written request must not be re-read by the Update consumer"
    );
}

#[test]
fn default_tab_adopts_existing_space_when_none_active() {
    let _home = HomeEnvGuard::use_temp_home("default-tab-adopts-space");
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutSpawnPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_systems(Startup, request_default);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: crate::settings::WindowSettings { padding: 0.0 },
        pane: crate::settings::PaneSettings::default(),
        side_sheet: crate::settings::SideSheetSettings::default(),
        focus_ring: crate::settings::FocusRingSettings::default(),
    });

    app.world_mut().spawn(Main);
    app.world_mut().spawn(PrimaryWindow);
    let space = app.world_mut().spawn(crate::space::Space).id();
    app.world_mut().entity_mut(space).insert((
        crate::space::EffectiveStartupDir(Some(startup_dir.path().to_path_buf())),
        EffectiveStartupUrl("vmux://sessions/vibe/".to_string()),
    ));

    app.update();

    let mut tabs = app.world_mut().query_filtered::<&ChildOf, With<Tab>>();
    let child_of = tabs
        .iter(app.world())
        .next()
        .expect("a default tab should be spawned");
    assert_eq!(
        child_of.get(),
        space,
        "default tab must be parented under the existing space, not Main"
    );
}

#[test]
fn visible_fills_monitor_window_sync_clears_top_left_padding() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, persist);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: crate::settings::WindowSettings { padding: 16.0 },
        pane: crate::settings::PaneSettings::default(),
        side_sheet: crate::settings::SideSheetSettings::default(),
        focus_ring: crate::settings::FocusRingSettings::default(),
    });
    let window = app
        .world_mut()
        .spawn((
            Window {
                resolution: (1200, 800).into(),
                ..Default::default()
            },
            PrimaryWindow,
        ))
        .id();
    app.world_mut().spawn(Monitor {
        name: None,
        physical_width: 1200,
        physical_height: 800,
        physical_position: IVec2::ZERO,
        refresh_rate_millihertz: None,
        scale_factor: 1.0,
        video_modes: Vec::new(),
    });
    let root = app
        .world_mut()
        .spawn((VmuxWindow, HostWindow(window), Node::default()))
        .id();

    app.update();

    let node = app.world().get::<Node>(root).expect("window node");
    assert_eq!(node.padding.top, Val::Px(0.0));
    assert_eq!(node.padding.left, Val::Px(0.0));
    assert_eq!(node.padding.right, Val::Px(16.0));
    assert_eq!(node.padding.bottom, Val::Px(16.0));
}

#[test]
fn window_geometry_round_trips_position_size_fullscreen() {
    let g = WindowGeometry {
        fullscreen: true,
        position: Some(IVec2::new(100, 200)),
        size: Some(Vec2::new(1280.0, 800.0)),
    };
    assert_eq!(g, g);
    assert_eq!(g.position, Some(IVec2::new(100, 200)));
    assert_eq!(g.size, Some(Vec2::new(1280.0, 800.0)));
    assert!(g.fullscreen);
    assert_eq!(
        WindowGeometry::default(),
        WindowGeometry {
            fullscreen: false,
            position: None,
            size: None,
        }
    );
}

#[test]
fn cold_start_seeds_default_tab_for_window_parented_space() {
    let _home = HomeEnvGuard::use_temp_home("cold-start-window-parented-space");
    let startup_dir = vmux_test::TestTempDir::new("vmux-layout-window").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        WindowLayoutPlugin,
    ))
    .add_message::<crate::LauncherDismissRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<crate::stack::CloseStackRequest>()
    .configure_sets(
        Startup,
        (
            LayoutStartupSet::Window,
            LayoutStartupSet::Store,
            LayoutStartupSet::DefaultTab,
            LayoutStartupSet::Post,
        )
            .chain(),
    )
    .add_systems(
        Startup,
        (
            move |mains: Query<Entity, With<Main>>, mut commands: Commands| {
                let main = mains.single().expect("primary window main");
                commands.spawn((
                    crate::space::SpaceBundle::default(),
                    Active,
                    crate::space::EffectiveStartupDir(Some(startup_dir.path().to_path_buf())),
                    EffectiveStartupUrl("vmux://start/".to_string()),
                    ChildOf(main),
                ));
            },
            ApplyDeferred,
        )
            .chain()
            .after(LayoutStartupSet::Window)
            .before(LayoutStartupSet::DefaultTab),
    );
    app.world_mut().spawn(test_settings(0.0));

    let window = app
        .world_mut()
        .spawn((
            Window {
                visible: false,
                focused: false,
                ..Default::default()
            },
            PrimaryWindow,
        ))
        .id();

    app.update();

    assert!(app.world().entity(window).contains::<Active>());
    let mut tabs = app.world_mut().query_filtered::<Entity, With<Tab>>();
    assert_eq!(tabs.iter(app.world()).count(), 1);
}
