use super::*;
use bevy_ecs::message::Messages;
use bevy_ecs::system::SystemState;
use bevy_window::OnMonitor;
use vmux_layout::settings::LayoutSettings;
use vmux_layout::space::Space;
use vmux_layout::window::{WindowHierarchy, WindowLayoutPlugin};

fn test_monitor(x: i32, y: i32, width: u32, height: u32) -> Monitor {
    Monitor {
        name: Some("test".to_string()),
        physical_height: height,
        physical_width: width,
        physical_position: IVec2::new(x, y),
        refresh_rate_millihertz: Some(60_000),
        scale_factor: 1.0,
        video_modes: Vec::new(),
    }
}

fn relocate_app() -> App {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, relocate_to_live_display);
    app
}

fn spawn_primary_window(app: &mut App, position: IVec2) -> Entity {
    app.world_mut()
        .spawn((
            Window {
                position: WindowPosition::At(position),
                ..Default::default()
            },
            PrimaryWindow,
        ))
        .id()
}

#[test]
fn despawning_monitor_keeps_linked_window() {
    let mut world = World::new();
    let monitor = world.spawn(test_monitor(0, 0, 1920, 1080)).id();
    let window = world.spawn(Window::default()).id();
    world.entity_mut(window).insert(OnMonitor(monitor));

    world.entity_mut(monitor).despawn();

    assert!(world.get_entity(window).is_ok());
}

#[test]
fn off_all_monitors_detects_stranded_window() {
    let stranded = IRect::from_corners(IVec2::new(5000, 5000), IVec2::new(6280, 5720));
    let overlapping = IRect::from_corners(IVec2::new(100, 100), IVec2::new(1380, 820));

    assert!(MonitorBounds::off_all(&[], stranded));

    let monitor = test_monitor(0, 0, 1920, 1080);
    let displays = [MonitorBounds::from((&monitor, false))];
    assert!(MonitorBounds::off_all(&displays, stranded));
    assert!(!MonitorBounds::off_all(&displays, overlapping));
}

#[test]
fn stranded_window_is_recentered_on_primary() {
    let mut app = relocate_app();
    let window = spawn_primary_window(&mut app, IVec2::new(5000, 5000));
    app.world_mut().spawn(test_monitor(0, 0, 1920, 1080));

    app.update();

    assert!(matches!(
        app.world().get::<Window>(window).unwrap().position,
        WindowPosition::Centered(MonitorSelection::Primary)
    ));
}

#[test]
fn window_on_a_monitor_is_left_in_place() {
    let mut app = relocate_app();
    let window = spawn_primary_window(&mut app, IVec2::new(100, 100));
    app.world_mut().spawn(test_monitor(0, 0, 1920, 1080));

    app.update();

    assert!(matches!(
        app.world().get::<Window>(window).unwrap().position,
        WindowPosition::At(position) if position == IVec2::new(100, 100)
    ));
}

#[test]
fn zero_monitors_does_not_relocate() {
    let mut app = relocate_app();
    let window = spawn_primary_window(&mut app, IVec2::new(100, 100));
    let monitor = app.world_mut().spawn(test_monitor(0, 0, 1920, 1080)).id();
    app.update();

    app.world_mut().get_mut::<Window>(window).unwrap().position =
        WindowPosition::At(IVec2::new(5000, 5000));
    app.world_mut().entity_mut(monitor).despawn();
    app.update();

    assert!(matches!(
        app.world().get::<Window>(window).unwrap().position,
        WindowPosition::At(position) if position == IVec2::new(5000, 5000)
    ));
}

#[test]
fn new_window_command_spawns_a_full_window_request() {
    let mut app = App::new();
    app.add_message::<NewWindowRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, open_windows);
    app.world_mut()
        .resource_mut::<Messages<NewWindowRequest>>()
        .write(NewWindowRequest);

    app.update();

    let windows: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, (With<Window>, With<NewWindowWorkspace>)>()
        .iter(app.world())
        .collect();
    assert_eq!(windows.len(), 1);
    assert!(
        app.world()
            .entity(windows[0])
            .contains::<vmux_ecs::Active>()
    );
}

#[test]
fn new_window_builds_its_layout_in_the_request_frame() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_plugins((WindowLayoutPlugin, WindowPlugin));
    app.world_mut().spawn(LayoutSettings::default());
    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, vmux_ecs::Active));
    app.update();
    app.world_mut()
        .resource_mut::<Messages<NewWindowRequest>>()
        .write(NewWindowRequest);

    app.update();

    let new_window = app
        .world_mut()
        .query_filtered::<Entity, (With<Window>, Without<PrimaryWindow>)>()
        .single(app.world())
        .unwrap();
    let has_root = app
        .world_mut()
        .query_filtered::<(Entity, &HostWindow), With<VmuxWindow>>()
        .iter(app.world())
        .any(|(_, host)| host.0 == new_window);
    let has_space = {
        let world = app.world_mut();
        let mut state = SystemState::<(WindowHierarchy, Query<Entity, With<Space>>)>::new(world);
        let (hierarchy, spaces) = state.get(world).unwrap();
        spaces
            .iter()
            .any(|space| hierarchy.get(space) == Some(new_window))
    };

    assert!(has_root);
    assert!(has_space);
}

#[test]
fn closing_one_of_two_windows_despawns_only_its_shell() {
    let mut app = App::new();
    app.add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, close_windows);
    let first = app.world_mut().spawn(Window::default()).id();
    let second = app.world_mut().spawn(Window::default()).id();
    let first_root = app.world_mut().spawn((VmuxWindow, HostWindow(first))).id();
    let second_root = app.world_mut().spawn((VmuxWindow, HostWindow(second))).id();
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(second));

    app.update();

    assert!(app.world().get_entity(first).is_ok());
    assert!(app.world().get_entity(first_root).is_ok());
    assert!(app.world().get_entity(second).is_err());
    assert!(app.world().get_entity(second_root).is_err());
}

#[test]
fn closing_every_window_in_one_update_keeps_the_last_shell() {
    let mut app = App::new();
    app.add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, close_windows);
    let first = app.world_mut().spawn(Window::default()).id();
    let second = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(first));
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(second));

    app.update();

    let windows: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<Window>>()
        .iter(app.world())
        .collect();
    assert_eq!(windows, vec![second]);
    assert!(app.world().entity(second).contains::<PrimaryWindow>());
}

#[test]
fn closing_primary_and_its_first_successor_promotes_the_final_window() {
    let mut app = App::new();
    app.add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, close_windows);
    let primary = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let next = app.world_mut().spawn(Window::default()).id();
    let final_window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(primary));
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(next));

    app.update();

    assert!(app.world().get_entity(primary).is_err());
    assert!(app.world().get_entity(next).is_err());
    assert!(app.world().entity(final_window).contains::<PrimaryWindow>());
}

#[test]
fn closing_the_primary_window_promotes_the_remaining_window() {
    let mut app = App::new();
    app.add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, close_windows);
    let primary = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let remaining = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(primary));

    app.update();

    assert!(app.world().get_entity(primary).is_err());
    assert!(app.world().entity(remaining).contains::<PrimaryWindow>());
    assert!(
        app.world()
            .entity(remaining)
            .contains::<WindowRestoreComplete>()
    );
}

#[test]
fn promoted_secondary_window_keeps_capturing_geometry_and_fullscreen() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::runtime::HideAllWindowsRequest>()
        .add_message::<CloseVmuxWindow>()
        .add_systems(Update, (close_windows, capture_geometry).chain());
    let primary = app
        .world_mut()
        .spawn((
            Window::default(),
            PrimaryWindow,
            WindowFullscreen::default(),
            WindowRestoreComplete,
        ))
        .id();
    let secondary = app
        .world_mut()
        .spawn((
            Window {
                resolution: (1024, 768).into(),
                position: WindowPosition::At(IVec2::new(80, 120)),
                ..Default::default()
            },
            WindowFullscreen::default(),
        ))
        .id();
    app.world_mut().spawn(WindowGeometry::default());
    app.world_mut()
        .resource_mut::<Messages<CloseVmuxWindow>>()
        .write(CloseVmuxWindow(primary));

    app.update();
    app.update();

    assert!(app.world().get_entity(primary).is_err());
    assert!(app.world().entity(secondary).contains::<PrimaryWindow>());
    assert!(
        app.world()
            .entity(secondary)
            .contains::<WindowRestoreComplete>()
    );
    let geom = app
        .world_mut()
        .query::<&WindowGeometry>()
        .single(app.world())
        .unwrap();
    assert_eq!(geom.position, Some(IVec2::new(80, 120)));
    assert_eq!(geom.size, Some(Vec2::new(1024.0, 768.0)));
    assert!(!geom.fullscreen);

    app.world_mut()
        .get_mut::<WindowFullscreen>(secondary)
        .unwrap()
        .0 = true;
    app.update();

    let geom = app
        .world_mut()
        .query::<&WindowGeometry>()
        .single(app.world())
        .unwrap();
    assert!(geom.fullscreen);
    assert_eq!(geom.position, Some(IVec2::new(80, 120)));
    assert_eq!(geom.size, Some(Vec2::new(1024.0, 768.0)));
}

fn geometry_app() -> App {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    app.world_mut().spawn((
        Window {
            resolution: (1200, 800).into(),
            position: WindowPosition::At(IVec2::new(40, 60)),
            ..Default::default()
        },
        PrimaryWindow,
        WindowFullscreen::default(),
    ));
    app
}

#[test]
fn apply_geometry_sets_window_position_and_size() {
    let mut app = geometry_app();
    app.add_systems(Update, restore_geometry);
    app.world_mut().spawn(WindowGeometry {
        fullscreen: false,
        position: Some(IVec2::new(123, 456)),
        size: Some(Vec2::new(640.0, 480.0)),
    });
    app.update();

    let window = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    assert!(matches!(window.position, WindowPosition::At(p) if p == IVec2::new(123, 456)));
    assert_eq!(window.resolution.physical_width(), 640);
    assert_eq!(window.resolution.physical_height(), 480);
}

#[test]
fn apply_geometry_inserts_pending_fullscreen_intent() {
    let mut app = geometry_app();
    app.add_systems(Update, restore_geometry);
    app.world_mut().spawn(WindowGeometry {
        fullscreen: true,
        position: None,
        size: None,
    });
    app.update();

    let pending = app
        .world_mut()
        .query_filtered::<&PendingFullscreenRestore, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    assert!(pending.0);
}

#[test]
fn capture_records_windowed_frame_when_not_fullscreen() {
    let mut app = geometry_app();
    let primary = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .entity_mut(primary)
        .insert(WindowRestoreComplete);
    app.world_mut().spawn(WindowGeometry::default());
    app.add_systems(Update, capture_geometry);
    app.update();

    let geom = app
        .world_mut()
        .query::<&WindowGeometry>()
        .single(app.world())
        .unwrap();
    assert_eq!(geom.position, Some(IVec2::new(40, 60)));
    assert_eq!(geom.size, Some(Vec2::new(1200.0, 800.0)));
    assert!(!geom.fullscreen);
}

#[test]
fn capture_preserves_windowed_frame_while_fullscreen() {
    let mut app = geometry_app();
    let primary = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .entity_mut(primary)
        .insert((WindowFullscreen(true), WindowRestoreComplete));
    app.world_mut().spawn(WindowGeometry {
        fullscreen: false,
        position: Some(IVec2::new(7, 8)),
        size: Some(Vec2::new(900.0, 600.0)),
    });
    app.add_systems(Update, capture_geometry);
    app.update();

    let geom = app
        .world_mut()
        .query::<&WindowGeometry>()
        .single(app.world())
        .unwrap();
    assert!(geom.fullscreen);
    assert_eq!(geom.position, Some(IVec2::new(7, 8)));
    assert_eq!(geom.size, Some(Vec2::new(900.0, 600.0)));
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
#[test]
fn window_mode_restore_marks_geometry_capture_ready() {
    let mut app = geometry_app();
    let primary = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .entity_mut(primary)
        .insert(PendingFullscreenRestore(false));
    app.add_message::<ExitFullscreenRequest>()
        .add_plugins(WindowFullscreenPlatformPlugin);
    app.update();

    assert!(
        app.world()
            .entity(primary)
            .contains::<WindowRestoreComplete>()
    );
    assert!(
        !app.world()
            .entity(primary)
            .contains::<PendingFullscreenRestore>()
    );
}

#[test]
fn default_window_fits_14_inch_macbook_pro_usable_bounds() {
    assert_eq!(DEFAULT_WINDOW_WIDTH, 1400);
    assert_eq!(DEFAULT_WINDOW_HEIGHT, 860);
    let mut app = relocate_app();
    let window = app
        .world_mut()
        .spawn((DesktopWindow::config(false), PrimaryWindow))
        .id();
    app.world_mut().spawn((
        Monitor {
            scale_factor: 2.0,
            ..test_monitor(0, 0, 3024, 1964)
        },
        PrimaryMonitor,
    ));

    app.update();

    let resolved = app.world().get::<Window>(window).unwrap().resolution.size();
    assert_eq!(resolved, Vec2::new(1400.0, 860.0));
}

#[test]
fn default_window_clamps_to_smaller_primary_monitor() {
    let mut app = relocate_app();
    let window = app
        .world_mut()
        .spawn((DesktopWindow::config(false), PrimaryWindow))
        .id();
    app.world_mut()
        .spawn((test_monitor(0, 0, 1280, 800), PrimaryMonitor));

    app.update();

    let resolved = app.world().get::<Window>(window).unwrap().resolution.size();
    assert_eq!(resolved, Vec2::new(1280.0, 720.0));
}

#[test]
fn restored_oversized_geometry_clamps_to_live_monitor() {
    let mut app = geometry_app();
    app.add_systems(Update, restore_geometry);
    app.world_mut().spawn((
        Monitor {
            scale_factor: 2.0,
            ..test_monitor(0, 0, 3024, 1964)
        },
        PrimaryMonitor,
    ));
    app.world_mut().spawn(WindowGeometry {
        fullscreen: false,
        position: Some(IVec2::new(40, 40)),
        size: Some(Vec2::new(2200.0, 1200.0)),
    });

    app.update();

    let resolved = app
        .world_mut()
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
        .resolution
        .size();
    assert_eq!(resolved, Vec2::new(1512.0, 902.0));
}

#[test]
fn background_launch_flag_parses_truthy_values_cross_platform() {
    assert!(DesktopWindow::background_enabled_for(Some("1")));
    assert!(DesktopWindow::background_enabled_for(Some("true")));
    assert!(DesktopWindow::background_enabled_for(Some("yes")));
    assert!(!DesktopWindow::background_enabled_for(Some("0")));
    assert!(!DesktopWindow::background_enabled_for(Some("false")));
    assert!(!DesktopWindow::background_enabled_for(None));
}
