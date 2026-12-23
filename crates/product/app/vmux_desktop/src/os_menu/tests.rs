use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Waker;

use super::entries::LocalizedSubmenu;
use super::*;
#[cfg(target_os = "macos")]
use crate::platform::{EditMenuControl, EditMenuHandles};
use bevy::ecs::message::Messages;
use bevy::window::Window;
#[cfg(target_os = "macos")]
use vmux_browser::HostFocusIntent;
use vmux_command::CommandPlugin;
use vmux_command::ResolvedLocale;
use vmux_layout::tab::TabClosed;
use vmux_menu::{Entry, EventSender, MenuPlugin, NativeMenuPlugin, Submenu};

#[cfg(target_os = "macos")]
#[test]
fn only_a_pane_that_binds_the_chords_takes_the_menu_away_from_the_platform() {
    let pane = HostFocusIntent::hosted_pane(Entity::PLACEHOLDER);
    let cases = [
        (pane, true, false),
        (pane, false, true),
        (HostFocusIntent::windowed(Entity::PLACEHOLDER), false, true),
        (HostFocusIntent::layout_view(), false, true),
        (HostFocusIntent::winit_host(), false, false),
    ];

    for (intent, binds_chords, want) in cases {
        assert_eq!(
            EditMenuHandles::items_enabled(intent, binds_chords),
            want,
            "{intent:?} with binds_chords={binds_chords}"
        );
    }
}

#[test]
fn root_menu_titles_use_requested_locale() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .insert_resource(ResolvedLocale(Locale::from("en-US")));
    app.world_mut().run_schedule(PreStartup);
    for (id, group) in [
        ("layout_cmd", "Layout"),
        ("terminal_cmd", "Terminal"),
        ("browser_cmd", "Browser"),
        ("service_cmd", "Service"),
        ("bookmark_cmd", "Bookmark"),
    ] {
        app.world_mut().spawn(CommandDefinition::new(id, id, group));
    }
    app.world_mut().run_schedule(Startup);

    app.world_mut().resource_mut::<ResolvedLocale>().0 = Locale::from("ja");
    app.world_mut().run_schedule(Update);

    let world = app.world_mut();
    let mut titles = world
        .query_filtered::<&Submenu, With<LocalizedSubmenu>>()
        .iter(world)
        .map(|submenu| submenu.title.clone())
        .collect::<Vec<_>>();
    titles.sort();
    let mut expected = vec![
        "レイアウト".to_string(),
        "ターミナル".to_string(),
        "ブラウザ".to_string(),
        "サービス".to_string(),
        "ブックマーク".to_string(),
        "編集".to_string(),
    ];
    expected.sort();
    assert_eq!(titles, expected);
}

#[test]
fn os_menu_applies_custom_ftl_overrides_from_resolved_locale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("en-AU.ftl"),
        "menu-edit = Custom Edit\nmenu-layout = Custom Layout\n",
    )
    .unwrap();
    let locale = Locale::from("en-AU");
    locale.load_overrides(dir.path());

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .insert_resource(ResolvedLocale(locale));
    app.world_mut().run_schedule(PreStartup);
    app.world_mut()
        .spawn(CommandDefinition::new("layout_cmd", "Layout Cmd", "Layout"));
    app.world_mut().run_schedule(Startup);

    let world = app.world_mut();
    let mut titles = world
        .query_filtered::<&Submenu, With<LocalizedSubmenu>>()
        .iter(world)
        .map(|submenu| submenu.title.clone())
        .collect::<Vec<_>>();
    titles.sort();
    assert_eq!(titles, vec!["Custom Edit", "Custom Layout"]);
}

#[test]
fn command_menu_selection_emits_command_invocation() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ));
    app.world_mut().run_schedule(PreStartup);
    let command = app
        .world_mut()
        .spawn(CommandDefinition::new(
            "terminal_next",
            "Next Terminal",
            "Terminal",
        ))
        .id();

    app.world_mut().write_message(Selection::new(command));
    app.world_mut().run_schedule(Update);

    let invocations = app
        .world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        invocations,
        vec![CommandInvocation::new(Entity::PLACEHOLDER, "terminal_next")]
    );
}

#[test]
fn startup_menu_bar_routes_command_events_and_wakes_job_wake() {
    struct WakeCount(AtomicUsize);

    impl std::task::Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let mut app = App::new();
    let wakes = Arc::new(WakeCount(AtomicUsize::new(0)));
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .insert_resource(vmux_ecs::JobWake(Waker::from(Arc::clone(&wakes))));
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().spawn(CommandDefinition::new(
        "terminal_next",
        "Next Terminal",
        "Terminal",
    ));
    app.world_mut().run_schedule(Startup);
    app.world_mut().run_schedule(PreUpdate);
    app.world_mut().run_schedule(PreUpdate);

    let sender = app.world().resource::<EventSender>().clone();
    sender.send("terminal_next");
    assert_eq!(wakes.0.load(Ordering::Acquire), 1);

    app.world_mut().run_schedule(Update);
    let invocations = app
        .world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        invocations,
        vec![CommandInvocation::new(Entity::PLACEHOLDER, "terminal_next")]
    );
    let world = app.world_mut();
    let state = world.query::<&OsMenuState>().single(world).unwrap();
    assert!(state.last_menu_command_at.is_some());
}

#[test]
fn close_menu_selection_emits_hide_windows_request() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ));
    app.world_mut().run_schedule(PreStartup);
    let close = app.world_mut().spawn(HideWindowsMenuEntry).id();

    app.world_mut().write_message(Selection::new(close));
    app.world_mut().run_schedule(Update);

    let requests = app
        .world_mut()
        .resource_mut::<Messages<crate::runtime::HideAllWindowsRequest>>()
        .drain()
        .count();
    assert_eq!(requests, 1);
}

#[cfg(feature = "tray")]
#[test]
fn quit_menu_selection_emits_quit_request() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ));
    app.world_mut().run_schedule(PreStartup);
    let quit = app.world_mut().spawn(QuitAppMenuEntry).id();

    app.world_mut().write_message(Selection::new(quit));
    app.world_mut().run_schedule(Update);

    let requests = app
        .world_mut()
        .resource_mut::<Messages<crate::runtime::QuitRequest>>()
        .drain()
        .count();
    assert_eq!(requests, 1);
}

#[test]
fn unsuppressed_window_close_hides_window() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<OpenRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(!app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn window_close_request_after_stack_close_command_is_suppressed() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn window_close_request_after_tab_close_is_suppressed() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().trigger(TabClosed);
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn window_close_request_after_hosted_page_open_is_suppressed() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::focused(Some("vmux://terminal".to_string())));
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn delayed_window_close_request_after_hosted_page_open_is_suppressed() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    {
        let world = app.world_mut();
        let mut state = world.query::<&mut OsMenuState>();
        state.single_mut(world).unwrap().last_hosted_page_open_at =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(1000));
    }
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn close_menu_item_disabled_when_all_windows_hidden() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().run_schedule(Startup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().run_schedule(Update);
    let enabled = {
        let world = app.world_mut();
        let mut entries = world.query_filtered::<&Entry, With<HideWindowsMenuEntry>>();
        entries.single(world).unwrap().enabled
    };
    assert!(enabled, "a visible window means Close is enabled");

    app.world_mut().get_mut::<Window>(window).unwrap().visible = false;
    app.world_mut().run_schedule(Update);
    let enabled = {
        let world = app.world_mut();
        let mut entries = world.query_filtered::<&Entry, With<HideWindowsMenuEntry>>();
        entries.single(world).unwrap().enabled
    };
    assert!(!enabled, "all windows hidden means Close is disabled");

    app.world_mut().get_mut::<Window>(window).unwrap().visible = true;
    app.world_mut().run_schedule(Update);
    let enabled = {
        let world = app.world_mut();
        let mut entries = world.query_filtered::<&Entry, With<HideWindowsMenuEntry>>();
        entries.single(world).unwrap().enabled
    };
    assert!(enabled, "showing a window re-enables Close");
}

#[test]
fn closing_last_desktop_window_emits_hide_all_windows_and_ignores_tui_windows() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<OpenRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let desktop = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .spawn((Window::default(), vmux_ecs::TuiWindow));
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window: desktop });

    app.world_mut().run_schedule(Update);

    assert!(!app.world().get::<Window>(desktop).unwrap().visible);
    let hide_count = app
        .world_mut()
        .resource_mut::<Messages<crate::runtime::HideAllWindowsRequest>>()
        .drain()
        .count();
    let close_count = app
        .world_mut()
        .resource_mut::<Messages<crate::window::CloseVmuxWindow>>()
        .drain()
        .count();
    assert_eq!(hide_count, 1);
    assert_eq!(close_count, 0);
}

#[test]
fn closing_one_of_two_desktop_windows_requests_close_without_hiding_all() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_app::VmuxEcsPlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin,
        OsMenuPlugin,
    ))
    .add_message::<CloseRequest>()
    .add_message::<OpenRequest>()
    .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let first = app.world_mut().spawn(Window::default()).id();
    let second = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window: second });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(first).unwrap().visible);
    assert!(app.world().get::<Window>(second).unwrap().visible);
    let hide_count = app
        .world_mut()
        .resource_mut::<Messages<crate::runtime::HideAllWindowsRequest>>()
        .drain()
        .count();
    let closed: Vec<Entity> = app
        .world_mut()
        .resource_mut::<Messages<crate::window::CloseVmuxWindow>>()
        .drain()
        .map(|msg| msg.0)
        .collect();
    assert_eq!(hide_count, 0);
    assert_eq!(closed, vec![second]);
}

#[cfg(feature = "tray")]
#[test]
fn quit_menu_selection_reaches_app_exit_in_the_same_frame_with_settings_flush() {
    let mut app = App::new();
    app.insert_resource(bevy::winit::WinitSettings::default())
        .insert_resource(bevy_cef::core::prelude::MessageLoopWakePolicy::default())
        .insert_resource(vmux_input::PointerInbox::default())
        .insert_resource(vmux_input::WheelInbox::default())
        .add_message::<vmux_input::PointerUpdated>()
        .add_plugins((
            MinimalPlugins,
            vmux_app::VmuxEcsPlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            vmux_ecs::TokioRuntimePlugin::default(),
            vmux_setting::SettingsRuntimePlugin,
            MenuPlugin,
            NativeMenuPlugin,
            CommandPlugin,
            OsMenuPlugin,
            crate::runtime::RuntimePlugin,
        ));
    app.world_mut()
        .spawn(vmux_setting::SystemAppearance::default());
    app.update();

    let quit = app.world_mut().spawn(QuitAppMenuEntry).id();
    app.world_mut().write_message(Selection::new(quit));
    app.update();

    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn exit_guards_stop_power_mode_updates_on_app_exit() {
    let custom = bevy::winit::WinitSettings {
        focused_mode: bevy::winit::UpdateMode::reactive_low_power(std::time::Duration::from_secs(
            99,
        )),
        unfocused_mode: bevy::winit::UpdateMode::reactive_low_power(
            std::time::Duration::from_secs(99),
        ),
    };
    let mut app = App::new();
    app.insert_resource(custom.clone())
        .insert_resource(bevy_cef::core::prelude::MessageLoopWakePolicy::default())
        .insert_resource(vmux_input::PointerInbox::default())
        .insert_resource(vmux_input::WheelInbox::default())
        .add_message::<vmux_input::PointerUpdated>()
        .add_plugins((
            MinimalPlugins,
            vmux_ecs::TokioRuntimePlugin::default(),
            crate::runtime::RuntimePlugin,
        ));
    #[cfg(target_os = "macos")]
    app.world_mut()
        .spawn(vmux_setting::SystemAppearance::default());
    app.world_mut().spawn(Window {
        visible: true,
        focused: true,
        ..default()
    });
    app.world_mut().write_message(AppExit::Success);
    app.update();

    assert_eq!(app.should_exit(), Some(AppExit::Success));
    let settings = app.world().resource::<bevy::winit::WinitSettings>();
    assert_eq!(settings.focused_mode, custom.focused_mode);
    assert_eq!(settings.unfocused_mode, custom.unfocused_mode);
}
