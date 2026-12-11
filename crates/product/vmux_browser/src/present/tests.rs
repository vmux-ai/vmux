use super::frame::HiddenWebviewSizing;
use super::layout::LayoutPresentationPlugin;
use super::*;
use crate::host::CommandBarRoute;
use crate::native_bridge::NativeBridge;
use bevy_cef::prelude::*;
use vmux_ecs::overlay::{OverlayState, WindowOverlay};
use vmux_ecs::{KeyboardOwner, PagePresented};
use vmux_flex::prelude::*;
use vmux_layout::Browser;
use vmux_layout::active_pane::ActiveStack;
use vmux_layout::{
    LayoutCef, pane::Pane, presentation::Layer as PresentationLayer, tab::Tab, window::VmuxWindow,
};

use crate::tests::test_app_settings_with_radius;
use bevy::ecs::system::RunSystemOnce;

use vmux_history::LastActivatedAt;
use vmux_layout::stack::Stack;

#[test]
fn the_user_ring_outranks_an_agent_ring_on_the_same_pane() {
    let mut world = World::new();
    let stack = world.spawn_empty().id();
    let settings = test_app_settings_with_radius(0.0);
    let user = &settings.layout.focus_ring.color;

    let agent = (
        "claude",
        ActiveStack {
            tab: None,
            pane: None,
            stack: Some(stack),
        },
    );
    let unfocused = ActiveStack::default();

    let (width, rgb) = super::frame::FocusRingOps::windowed_for(
        stack,
        &unfocused,
        2,
        Some(agent),
        Some("https://docs.rs/bevy_ecs"),
        &settings,
        1.0,
    );
    assert!(width > 0.0, "an agent's active pane draws a ring");
    assert_ne!(
        rgb,
        [user.r, user.g, user.b],
        "and it is not the user's colour"
    );

    let (own_width, _) = super::frame::FocusRingOps::windowed_for(
        stack,
        &unfocused,
        2,
        Some(agent),
        Some("vmux://sessions/claude"),
        &settings,
        1.0,
    );
    assert_eq!(
        own_width, 0.0,
        "an agent looking at its own session pane must not draw an agent focus border"
    );

    let (other_session_width, _) = super::frame::FocusRingOps::windowed_for(
        stack,
        &unfocused,
        2,
        Some(agent),
        Some("vmux://sessions/other-session"),
        &settings,
        1.0,
    );
    assert!(
        other_session_width > 0.0,
        "an agent looking at another session pane still draws a ring"
    );

    let focused = ActiveStack {
        stack: Some(stack),
        ..Default::default()
    };
    let (width, rgb) = super::frame::FocusRingOps::windowed_for(
        stack,
        &focused,
        2,
        Some(agent),
        Some("https://docs.rs/bevy_ecs"),
        &settings,
        1.0,
    );
    assert!(width > 0.0);
    assert_eq!(rgb, [user.r, user.g, user.b]);

    let (width, _) =
        super::frame::FocusRingOps::windowed_for(stack, &focused, 1, None, None, &settings, 1.0);
    assert_eq!(width, 0.0);
}

#[test]
fn browser_created_after_layout_visibility_is_revealed_on_its_first_native_frame() {
    assert!(WindowedFrameRect::needs_reveal(false, true, false));
    assert!(!WindowedFrameRect::needs_reveal(false, false, false));
    assert!(!WindowedFrameRect::needs_reveal(false, true, true));
}

#[test]
fn windowed_visibility_uses_layout_state() {
    assert!(WindowedFrameRect::is_visible(true, true, true, false));
    assert!(WindowedFrameRect::is_visible(true, true, false, true));
    assert!(!WindowedFrameRect::is_visible(false, true, true, true));
    assert!(!WindowedFrameRect::is_visible(true, false, true, true));
    assert!(!WindowedFrameRect::is_visible(true, true, false, false));
}

#[test]
fn windowed_page_stays_above_layout_until_layout_captures_pointer() {
    assert_eq!(
        WindowedFrameRect::z_position(false, PresentationLayer::Current),
        500.0
    );
    assert_eq!(
        WindowedFrameRect::z_position(true, PresentationLayer::Current),
        0.0
    );
}

#[test]
fn retained_tab_stays_above_its_incoming_replacement() {
    assert!(
        WindowedFrameRect::z_position(false, PresentationLayer::Retained)
            > WindowedFrameRect::z_position(false, PresentationLayer::Incoming)
    );
}

#[test]
fn page_inherits_the_layout_projection() {
    let mut app = App::new();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), PresentationLayer::Incoming))
        .id();
    let page = app.world_mut().spawn((Browser, ChildOf(tab))).id();

    let layer = app
        .world_mut()
        .run_system_once(move |queries: WindowFrameQueries| queries.presentation(page))
        .unwrap();

    assert_eq!(layer, PresentationLayer::Incoming);
}

#[test]
fn retained_ancestor_overrides_an_incoming_descendant() {
    let mut app = App::new();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), PresentationLayer::Retained))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PresentationLayer::Incoming, ChildOf(tab)))
        .id();
    let page = app.world_mut().spawn((Browser, ChildOf(stack))).id();

    let layer = app
        .world_mut()
        .run_system_once(move |queries: WindowFrameQueries| queries.presentation(page))
        .unwrap();

    assert_eq!(layer, PresentationLayer::Retained);
}

#[test]
fn hidden_or_collapsed_webviews_do_not_render() {
    assert!(!HiddenWebviewSizing::is_renderable(
        Vec2::ZERO,
        Some(&Visibility::Visible),
        false
    ));
    assert!(!HiddenWebviewSizing::is_renderable(
        Vec2::new(100.0, 0.0),
        Some(&Visibility::Visible),
        false
    ));
    assert!(!HiddenWebviewSizing::is_renderable(
        Vec2::new(100.0, 20.0),
        Some(&Visibility::Hidden),
        false
    ));
    assert!(HiddenWebviewSizing::is_renderable(
        Vec2::new(100.0, 20.0),
        Some(&Visibility::Visible),
        false
    ));
}

#[test]
fn hidden_pending_reveal_webviews_resize_before_reveal() {
    assert!(HiddenWebviewSizing::is_renderable(
        Vec2::new(100.0, 20.0),
        Some(&Visibility::Hidden),
        true
    ));
}

#[test]
fn inactive_tab_pages_keep_size_other_hidden_pages_collapse() {
    assert_eq!(
        super::frame::FrameSyncMemoryOps::hidden_webview_sizing(true, false),
        HiddenWebviewSizing::Render
    );
    assert_eq!(
        super::frame::FrameSyncMemoryOps::hidden_webview_sizing(true, true),
        HiddenWebviewSizing::Render
    );
    assert_eq!(
        super::frame::FrameSyncMemoryOps::hidden_webview_sizing(false, true),
        HiddenWebviewSizing::HideKeepSize
    );
    assert_eq!(
        super::frame::FrameSyncMemoryOps::hidden_webview_sizing(false, false),
        HiddenWebviewSizing::Collapse
    );
}

#[test]
fn layout_shell_osr_renders_above_player_page_osr() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_layout::LayoutContractPlugin,
        LayoutPresentationPlugin,
    ));

    let window = app.world_mut().spawn_empty().id();
    let glass = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(window),
            ComputedNode {
                size: Vec2::new(1200.0, 800.0),
                ..default()
            },
        ))
        .id();
    let layout = app
        .world_mut()
        .spawn((
            Browser,
            LayoutCef,
            Transform::default(),
            ComputedNode {
                size: Vec2::new(1200.0, 800.0),
                ..default()
            },
            WebviewSize(Vec2::ONE),
            ChildOf(glass),
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(1),
            PresentationLayer::Current,
            ChildOf(glass),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            ComputedNode {
                size: Vec2::new(1200.0, 740.0),
                ..default()
            },
            ChildOf(tab),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(1),
            PresentationLayer::Current,
            ChildOf(pane),
        ))
        .id();
    let page = app
        .world_mut()
        .spawn((
            Browser,
            Transform::default(),
            ComputedNode {
                size: Vec2::new(1200.0, 740.0),
                ..default()
            },
            WebviewSize(Vec2::ONE),
            ChildOf(stack),
        ))
        .id();

    app.update();

    let layout_z = app.world().get::<Transform>(layout).unwrap().translation.z;
    let page_z = app.world().get::<Transform>(page).unwrap().translation.z;

    assert!(layout_z > page_z);
    assert!(app.world().get::<PagePresented>(page).is_some());
}

#[test]
fn pending_tab_reveal_keeps_the_previous_osr_surface_presented() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_layout::LayoutContractPlugin,
        LayoutPresentationPlugin,
    ));

    let window = app.world_mut().spawn_empty().id();
    let glass = app
        .world_mut()
        .spawn((
            VmuxWindow,
            HostWindow(window),
            ComputedNode {
                size: Vec2::new(1200.0, 800.0),
                ..default()
            },
        ))
        .id();
    let previous_tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(1),
            PresentationLayer::Retained,
            ChildOf(glass),
        ))
        .id();
    let previous_pane = app
        .world_mut()
        .spawn((
            Pane,
            ComputedNode {
                size: Vec2::new(1200.0, 740.0),
                ..default()
            },
            ChildOf(previous_tab),
        ))
        .id();
    let previous_stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(1),
            PresentationLayer::Current,
            ChildOf(previous_pane),
        ))
        .id();
    let previous_page = app
        .world_mut()
        .spawn((
            Browser,
            Transform::default(),
            ComputedNode {
                size: Vec2::new(1200.0, 740.0),
                ..default()
            },
            WebviewSize(Vec2::ONE),
            ChildOf(previous_stack),
        ))
        .id();
    let incoming_tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(2),
            PresentationLayer::Incoming,
            vmux_layout::presentation::Transition::retain(previous_tab),
            ChildOf(glass),
        ))
        .id();
    let incoming_pane = app
        .world_mut()
        .spawn((
            Pane,
            ComputedNode {
                size: Vec2::new(1200.0, 740.0),
                ..default()
            },
            ChildOf(incoming_tab),
        ))
        .id();
    let incoming_stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            PresentationLayer::Current,
            ChildOf(incoming_pane),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        Transform::default(),
        ComputedNode {
            size: Vec2::new(1200.0, 740.0),
            ..default()
        },
        WebviewSize(Vec2::ONE),
        ChildOf(incoming_stack),
    ));

    app.update();

    assert!(app.world().get::<PagePresented>(previous_page).is_some());
    assert!(app.world().get::<Transform>(previous_page).unwrap().scale.x > 0.5);
}

#[test]
fn open_command_bar_is_exclusive_cef_keyboard_target() {
    let mut app = App::new();
    app.add_plugins((vmux_layout::LayoutContractPlugin, LayoutPresentationPlugin));
    let page = app.world_mut().spawn((Browser, KeyboardOwner)).id();
    let modal = app
        .world_mut()
        .spawn((
            Browser,
            WindowOverlay,
            Node {
                display: Display::Flex,
                ..default()
            },
            KeyboardOwner,
        ))
        .id();

    app.update();

    assert!(app.world().get::<KeyboardOwner>(modal).is_some());
    assert!(app.world().get::<KeyboardOwner>(page).is_none());
}

#[test]
fn only_the_focused_stack_owns_page_keyboard_input() {
    let mut app = App::new();
    app.add_plugins((vmux_layout::LayoutContractPlugin, LayoutPresentationPlugin));
    let focused_stack = app
        .world_mut()
        .spawn((Stack::default(), PresentationLayer::Current))
        .id();
    let other_stack = app
        .world_mut()
        .spawn((Stack::default(), PresentationLayer::Current))
        .id();
    app.world_mut().spawn(
        ActiveStack {
            stack: Some(focused_stack),
            ..Default::default()
        }
        .local_bundle(),
    );
    let focused_page = app
        .world_mut()
        .spawn((Browser, ChildOf(focused_stack)))
        .id();
    let other_page = app
        .world_mut()
        .spawn((Browser, KeyboardOwner, ChildOf(other_stack)))
        .id();

    app.update();

    assert!(app.world().get::<KeyboardOwner>(focused_page).is_some());
    assert!(app.world().get::<KeyboardOwner>(other_page).is_none());
}

#[test]
fn retained_page_releases_keyboard_while_the_incoming_stack_loads() {
    let mut app = App::new();
    app.add_plugins((vmux_layout::LayoutContractPlugin, LayoutPresentationPlugin));
    let retained_stack = app
        .world_mut()
        .spawn((Stack::default(), PresentationLayer::Retained))
        .id();
    let incoming_stack = app
        .world_mut()
        .spawn((Stack::default(), PresentationLayer::Incoming))
        .id();
    app.world_mut().spawn(
        ActiveStack {
            stack: Some(incoming_stack),
            ..Default::default()
        }
        .local_bundle(),
    );
    let retained_page = app
        .world_mut()
        .spawn((Browser, KeyboardOwner, ChildOf(retained_stack)))
        .id();
    let incoming_page = app
        .world_mut()
        .spawn((Browser, ChildOf(incoming_stack)))
        .id();

    app.update();

    assert!(app.world().get::<KeyboardOwner>(retained_page).is_none());
    assert!(app.world().get::<KeyboardOwner>(incoming_page).is_none());
}

#[test]
fn windowed_pages_hide_on_deactivate_and_first_show() {
    let just_deactivated = Entity::from_bits(1);
    let still_inactive = Entity::from_bits(2);
    let never_shown = Entity::from_bits(3);

    let hidden = [just_deactivated, still_inactive, never_shown];
    let prev_visible = [just_deactivated];
    let ever_shown = [just_deactivated, still_inactive];

    assert_eq!(
        super::frame::FrameSyncMemoryOps::pages_to_hide(&hidden, &prev_visible, &ever_shown, &[]),
        vec![just_deactivated, never_shown]
    );
}

#[test]
fn recreated_inactive_windowed_page_is_hidden() {
    let page = Entity::from_bits(1);

    assert_eq!(
        super::frame::FrameSyncMemoryOps::pages_to_hide(&[page], &[], &[page], &[page]),
        vec![page]
    );
}

#[test]
fn windowed_page_keeps_single_pane_top_edge_flat_under_header() {
    assert!(!WindowedFrameRect::all_corners(false, 1));
}

#[test]
fn windowed_page_rounds_when_layout_hidden_or_split() {
    assert!(WindowedFrameRect::all_corners(true, 1));
    assert!(WindowedFrameRect::all_corners(false, 2));
}

#[test]
fn single_pane_windowed_frame_matches_header_edges_without_side_gaps() {
    let pane = WindowedFrameRect {
        left: 60.2,
        top: 84.0,
        width: 150.6,
        height: 300.0,
    };
    let header = WindowedFrameRect {
        left: 72.1,
        top: 0.0,
        width: 130.8,
        height: 84.2,
    };

    let frame = WindowedFrameRect::for_page(pane, Some(header), 1);

    assert_eq!(
        frame,
        WindowedFrameRect {
            left: 73.0,
            top: 85.0,
            width: 129.0,
            height: 299.0,
        }
    );
}

#[test]
fn split_pane_windowed_frame_keeps_the_gap_the_layout_gave_it() {
    let pane = WindowedFrameRect {
        left: 610.2,
        top: 104.2,
        width: 560.6,
        height: 640.0,
    };
    let header = WindowedFrameRect {
        left: 150.0,
        top: 24.0,
        width: 1020.0,
        height: 72.2,
    };

    let frame = WindowedFrameRect::for_page(pane, Some(header), 2);

    assert_eq!(
        frame,
        WindowedFrameRect {
            left: 611.0,
            top: 105.0,
            width: 559.0,
            height: 639.0,
        }
    );
}

#[test]
fn windowed_frame_hit_test_uses_physical_page_bounds() {
    let frame = WindowedFrameRect {
        left: 100.0,
        top: 50.0,
        width: 400.0,
        height: 300.0,
    };

    assert!(NativeBridge::frame_contains(frame, Vec2::new(100.0, 50.0)));
    assert!(NativeBridge::frame_contains(frame, Vec2::new(500.0, 350.0)));
    assert!(!NativeBridge::frame_contains(frame, Vec2::new(99.0, 200.0)));
    assert!(!NativeBridge::frame_contains(
        frame,
        Vec2::new(300.0, 351.0)
    ));
}

#[test]
fn command_bar_windowed_frame_uses_measured_height() {
    let frame =
        CommandBarWindowedFrame::compute(1600.0, 1000.0, 2.0, Some(Vec2::new(500.0, 220.0)), None)
            .unwrap();

    assert!((frame.left_px - 224.0).abs() < 0.01);
    assert!((frame.top_px - 150.0).abs() < 0.01);
    assert!((frame.width_px - 1152.0).abs() < 0.01);
    assert!((frame.height_px - 440.0).abs() < 0.01);
}

#[test]
fn command_bar_windowed_frame_clamps_height_to_window() {
    let frame =
        CommandBarWindowedFrame::compute(800.0, 500.0, 1.0, Some(Vec2::new(500.0, 1000.0)), None)
            .unwrap();

    assert!((frame.top_px - 75.0).abs() < 0.01);
    assert!((frame.height_px - 409.0).abs() < 0.01);
}

#[test]
fn command_bar_windowed_frame_centers_in_page_workspace() {
    let frame = CommandBarWindowedFrame::compute(
        1600.0,
        1000.0,
        2.0,
        Some(Vec2::new(500.0, 220.0)),
        Some(WindowedFrameRect {
            left: 300.0,
            top: 100.0,
            width: 1200.0,
            height: 800.0,
        }),
    )
    .unwrap();

    assert!((frame.left_px - 332.0).abs() < 0.01);
    assert!((frame.top_px - 220.0).abs() < 0.01);
    assert!((frame.width_px - 1136.0).abs() < 0.01);
    assert!((frame.height_px - 440.0).abs() < 0.01);
}

#[test]
fn published_route_is_the_only_source_of_command_bar_hit_state() {
    let frame = CommandBarWindowedFrame {
        left_px: 100.0,
        top_px: 50.0,
        width_px: 200.0,
        height_px: 100.0,
    };

    let before = CommandBarRoute::current().generation;
    CommandBarWindowedFrame::publish_route(true, Some(frame), 2.0);
    let published = CommandBarRoute::current();
    assert_eq!(published.generation, before.wrapping_add(1));
    assert_eq!(published.scale, 2.0);

    CommandBarWindowedFrame::publish_route(false, Some(frame), 1.0);
    assert!(!CommandBarRoute::current().owns_input);
}

#[test]
fn revealing_command_bar_owns_input_while_its_view_stays_parked() {
    let revealing = OverlayState::resolve(Display::Flex, Visibility::Hidden, true, false);

    assert!(revealing.owns_input());
    assert!(!revealing.is_shown());
    assert!(CommandBarWindowedFrame::should_render_hidden(
        Display::Flex,
        Visibility::Hidden
    ));
}

#[test]
fn collapsed_command_bar_view_is_never_render_hidden() {
    assert!(!CommandBarWindowedFrame::should_render_hidden(
        Display::None,
        Visibility::Hidden
    ));
    assert!(!CommandBarWindowedFrame::should_render_hidden(
        Display::Flex,
        Visibility::Visible
    ));
}
