use super::*;
use crate::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use bevy_math::prelude::*;
use bevy_window::{Monitor, MonitorSelection, PrimaryWindow, WindowMode};
use vmux_ecs::time::TimePlugin;

#[test]
fn layout_animation_starts_at_input_time_after_an_idle_gap() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        TogglePlugin,
    ))
    .insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs(10),
    ));
    app.world_mut().spawn(LayoutSettings::default());
    let window = app.world_mut().spawn(Window::default()).id();
    let root = app
        .world_mut()
        .spawn((
            HostWindow(window),
            crate::window::WindowHost(window),
            VmuxWindow,
            Node::default(),
        ))
        .id();
    let header = app
        .world_mut()
        .spawn((Header, Open, Node::default(), ChildOf(root)))
        .id();
    app.update();
    let started = app.world().resource::<Time>().elapsed();
    app.world_mut().entity_mut(window).insert(LayoutTransition {
        hide: true,
        elapsed: 0.0,
        started,
        header_start: 80.0,
        side_sheet_start: 240.0,
        pad_top_start: 0.0,
        pad_left_start: 0.0,
        gap_start: 8.0,
        header_end: 0.0,
        side_sheet_end: 0.0,
        pad_top_end: 0.0,
        pad_left_end: 0.0,
        gap_end: 0.0,
    });
    app.insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    app.update();
    assert_eq!(
        app.world().get::<Node>(header).unwrap().height,
        Val::Px(80.0)
    );
    assert!(app.world().entity(window).contains::<LayoutTransition>());
    app.insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(60),
    ));
    app.update();
    assert_eq!(
        app.world().get::<Node>(header).unwrap().height,
        Val::Px(10.0)
    );
    assert!(app.world().entity(window).contains::<LayoutTransition>());
    app.update();
    assert_eq!(
        app.world().get::<Node>(header).unwrap().height,
        Val::Px(0.0)
    );
    assert!(!app.world().entity(window).contains::<LayoutTransition>());
}

#[test]
fn visible_fullscreen_layout_clears_top_left_padding() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, sync_window_padding);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 16.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    });
    let window = app
        .world_mut()
        .spawn((
            Window {
                mode: WindowMode::BorderlessFullscreen(MonitorSelection::Current),
                ..Default::default()
            },
            PrimaryWindow,
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(window),
            crate::window::WindowHost(window),
            Node::default(),
        ))
        .id();

    app.update();

    let node = app.world().get::<Node>(root).expect("window node");
    assert_eq!(node.padding.top, Val::Px(0.0));
    assert_eq!(node.padding.left, Val::Px(0.0));
}

#[test]
fn visible_maximized_layout_clears_top_left_padding() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, sync_window_padding);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 16.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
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
        .spawn((
            VmuxWindow,
            HostWindow(window),
            crate::window::WindowHost(window),
            Node::default(),
        ))
        .id();

    app.update();

    let node = app.world().get::<Node>(root).expect("window node");
    assert_eq!(node.padding.top, Val::Px(0.0));
    assert_eq!(node.padding.left, Val::Px(0.0));
}

#[test]
fn hidden_layout_uses_top_left_padding() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, sync_window_padding);
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 16.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    });
    let window = app
        .world_mut()
        .spawn((
            Window {
                resolution: (1200, 800).into(),
                ..Default::default()
            },
            PrimaryWindow,
            LayoutHidden,
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(window),
            crate::window::WindowHost(window),
            Node::default(),
        ))
        .id();

    app.update();

    let node = app.world().get::<Node>(root).expect("window node");
    assert_eq!(node.padding.top, Val::Px(16.0));
    assert_eq!(node.padding.left, Val::Px(16.0));
}

#[test]
fn toggle_changes_only_the_focused_window() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        TogglePlugin,
    ))
    .insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(60),
    ));
    app.world_mut().spawn(LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 16.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    });
    let first_window = app.world_mut().spawn(Window::default()).id();
    let second_window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .entity_mut(first_window)
        .insert(vmux_ecs::Active);
    let first_root = app
        .world_mut()
        .spawn((
            HostWindow(first_window),
            crate::window::WindowHost(first_window),
            VmuxWindow,
            Node {
                column_gap: Val::Px(8.0),
                ..Default::default()
            },
        ))
        .id();
    let second_root = app
        .world_mut()
        .spawn((
            HostWindow(second_window),
            crate::window::WindowHost(second_window),
        ))
        .id();
    let first_header = app
        .world_mut()
        .spawn((Header, Open, Node::default(), ChildOf(first_root)))
        .id();
    let first_sheet = app
        .world_mut()
        .spawn((
            SideSheet,
            SideSheetPosition::Left,
            Open,
            Node::default(),
            ChildOf(first_root),
        ))
        .id();
    let second_header = app
        .world_mut()
        .spawn((Header, Open, Node::default(), ChildOf(second_root)))
        .id();
    let second_sheet = app
        .world_mut()
        .spawn((
            SideSheet,
            SideSheetPosition::Left,
            Open,
            Node::default(),
            ChildOf(second_root),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<ToggleLayoutRequest>>()
        .write(ToggleLayoutRequest);

    app.update();

    assert!(app.world().entity(first_window).contains::<LayoutHidden>());
    assert!(
        app.world()
            .entity(first_window)
            .contains::<LayoutTransition>()
    );
    assert!(!app.world().entity(second_window).contains::<LayoutHidden>());
    assert!(app.world().entity(first_header).contains::<Open>());
    assert!(app.world().entity(first_sheet).contains::<Open>());
    assert!(app.world().entity(second_header).contains::<Open>());
    assert!(app.world().entity(second_sheet).contains::<Open>());
    app.update();
    app.update();
    assert!(!app.world().entity(first_header).contains::<Open>());
    assert!(!app.world().entity(first_sheet).contains::<Open>());
    assert_eq!(
        app.world().get::<Node>(first_header).unwrap().height,
        Val::Px(0.0)
    );
    assert_eq!(
        app.world().get::<Node>(first_root).unwrap().column_gap,
        Val::Px(0.0)
    );
    let padding = app.world().get::<Node>(first_root).unwrap().padding;
    app.world_mut()
        .resource_mut::<Messages<ToggleUrlBarRequest>>()
        .write(ToggleUrlBarRequest);
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world().entity(first_window).contains::<LayoutHidden>());
    assert!(!app.world().entity(first_window).contains::<UrlBarHidden>());
    assert!(!app.world().entity(first_sheet).contains::<Open>());
    assert_eq!(
        app.world().get::<Node>(first_header).unwrap().height,
        Val::Px(CEF_RESERVED_HEIGHT_PX)
    );
    assert_eq!(
        app.world().get::<Node>(first_root).unwrap().padding,
        padding
    );
    app.world_mut().entity_mut(first_sheet).insert(Open);
    app.world_mut().get_mut::<Node>(first_sheet).unwrap().width = Val::Px(120.0);
    app.world_mut()
        .resource_mut::<Messages<ToggleUrlBarRequest>>()
        .write(ToggleUrlBarRequest);
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world().entity(first_sheet).contains::<Open>());
    assert_eq!(
        app.world().get::<Node>(first_sheet).unwrap().width,
        Val::Px(120.0)
    );
}
