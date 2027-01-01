use super::entries::LocalizedSubmenu;
use super::*;
#[cfg(target_os = "macos")]
use crate::platform::EditMenuEnabled;
use bevy_state::app::StatesPlugin;
use bevy_window::Window;
#[cfg(target_os = "macos")]
use vmux_browser::{HostFocusIntent, HostFocusTarget};
use vmux_cef::core::prelude::MessageLoopWake;
use vmux_command::CommandPlugin;
use vmux_command::ResolvedLocale;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::time::TimePlugin;
use vmux_i18n::OverridesLoaded;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_shell::tab::TabClosed;
use vmux_test::{Driver, JobWake, TempDir};
use vmux_window::menu::{
    About, Entry, EventSender, MenuBar, MenuPlugin, NativeMenuPlugin, Predefined, Separator,
    Submenu,
};

fn os_menu_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_app::VmuxEcsPlugin,
        ManifestPlugin::new(vmux_app::AppFeature::MANIFEST),
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        MenuPlugin,
        NativeMenuPlugin,
        CommandPlugin::default(),
        OsMenuPlugin,
    ));
    app
}

fn top_level_titles(world: &mut World) -> Vec<String> {
    let bar = world
        .query_filtered::<Entity, With<MenuBar>>()
        .single(world)
        .expect("single MenuBar");
    let children: Vec<Entity> = world
        .get::<Children>(bar)
        .expect("menu bar children")
        .iter()
        .collect();
    children
        .into_iter()
        .map(|entity| {
            world
                .get::<Submenu>(entity)
                .expect("top-level submenu")
                .title
                .clone()
        })
        .collect()
}

#[cfg(target_os = "macos")]
#[test]
fn only_a_pane_that_binds_the_chords_takes_the_menu_away_from_the_platform() {
    let pane = HostFocusIntent {
        kind: HostFocusTarget::HostedPane,
        entity: Some(Entity::PLACEHOLDER),
    };
    let cases = [
        (pane, true, false),
        (pane, false, true),
        (
            HostFocusIntent {
                kind: HostFocusTarget::Windowed,
                entity: Some(Entity::PLACEHOLDER),
            },
            false,
            true,
        ),
        (
            HostFocusIntent {
                kind: HostFocusTarget::LayoutView,
                entity: None,
            },
            false,
            true,
        ),
        (HostFocusIntent::default(), false, false),
    ];

    for (intent, binds_chords, want) in cases {
        assert_eq!(
            EditMenuEnabled::from((intent, binds_chords)).0,
            Some(want),
            "{intent:?} with binds_chords={binds_chords}"
        );
    }
}

#[test]
fn menu_bar_has_exact_curated_top_level_menus_and_excludes_feature_groups() {
    let mut app = os_menu_app();
    app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
    app.world_mut().run_schedule(PreStartup);
    for (id, label, group) in [
        ("open_in_new_tab", "Open in New Tab", "Browser > Open"),
        ("command_bar_open", "Command Bar", "Command Bar"),
        ("browser_reload", "Reload", "Browser > Navigation"),
        ("git_pull", "Pull", "Git"),
        ("editor_save", "Save File", "Editor"),
        ("terminal_next", "Next Terminal", "Terminal"),
        ("toggle_pane", "Next Pane", "Layout > Pane"),
        ("tasks_new", "New Task", "Tasks"),
        ("sessions_new", "New Session", "Sessions"),
        ("vault_sync", "Sync Vault", "Vault"),
        ("service_open", "Open Service Monitor", "Service"),
        ("bookmark_new_folder", "New Folder", "Bookmark"),
        ("annotate_toggle", "Toggle Annotate Mode", "Workspace"),
        ("meta_probe", "Meta Probe", "meta"),
    ] {
        app.world_mut().spawn(CommandDefinition {
            id: id.into(),
            label: label.into(),
            group: group.into(),
            ..Default::default()
        });
    }
    app.world_mut().run_schedule(Startup);

    let titles = top_level_titles(app.world_mut());
    assert_eq!(titles.len(), 6);
    assert!(
        titles[0].starts_with(vmux_profile::Product::NAME),
        "app menu title should start with product name, got {}",
        titles[0]
    );
    let branch = env!("VMUX_GIT_BRANCH");
    if !branch.is_empty() {
        assert!(
            !titles[0].contains(branch),
            "app menu title must stay compact without git branch, got {}",
            titles[0]
        );
    }
    assert_eq!(&titles[1..], ["File", "Edit", "View", "Window", "Help"]);

    for forbidden in [
        "Git",
        "Editor",
        "Terminal",
        "Layout",
        "Tasks",
        "Sessions",
        "Vault",
        "Service",
        "Bookmark",
        "Command Bar",
        "Workspace",
        "meta",
    ] {
        assert!(
            !titles.iter().any(|title| title == forbidden),
            "feature group {forbidden} must not appear in top-level menu bar"
        );
    }

    let world = app.world_mut();
    let about = world.query::<&About>().single(world).expect("single About");
    let version = about.version.as_deref().expect("about version");
    assert!(version.contains(env!("CARGO_PKG_VERSION")));
    if matches!(env!("VMUX_BUILD_PROFILE"), "local" | "dev") {
        assert!(version.contains(env!("VMUX_GIT_HASH")));
        if !branch.is_empty() {
            assert!(version.contains(branch));
        }
    }

    let predefined: Vec<Predefined> = world.query::<&Predefined>().iter(world).copied().collect();
    for expected in [
        Predefined::About,
        Predefined::Services,
        Predefined::Hide,
        Predefined::HideOthers,
        Predefined::ShowAll,
        Predefined::Undo,
        Predefined::Redo,
        Predefined::Cut,
        Predefined::Copy,
        Predefined::Paste,
        Predefined::SelectAll,
        Predefined::Minimize,
        Predefined::Maximize,
        Predefined::Fullscreen,
        Predefined::BringAllToFront,
    ] {
        assert!(
            predefined.contains(&expected),
            "missing predefined item {expected:?}"
        );
    }
}

#[test]
fn root_menu_titles_use_requested_locale() {
    let mut app = os_menu_app();
    app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().run_schedule(Startup);

    app.world_mut()
        .query::<&mut ResolvedLocale>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = Locale::from("ja");
    app.world_mut().run_schedule(Update);

    let titles = top_level_titles(app.world_mut());
    assert_eq!(
        &titles[1..],
        ["ファイル", "編集", "表示", "ウインドウ", "ヘルプ"]
    );

    let world = app.world_mut();
    let settings_label = world
        .query_filtered::<&Entry, With<CommandMenuEntry>>()
        .iter(world)
        .find(|entry| entry.id.as_deref() == Some("open_settings"))
        .map(|entry| entry.label.clone());
    assert_eq!(settings_label.as_deref(), Some("設定"));
}

#[test]
fn os_menu_applies_custom_ftl_overrides_from_resolved_locale() {
    let dir = TempDir::new("vmux-desktop-menu").unwrap();
    dir.write_file(
        "en-AU.ftl",
        "menu-file = Custom File\nmenu-edit = Custom Edit\nmenu-view = Custom View\nmenu-window = Custom Window\nmenu-help = Custom Help\n",
    )
    .unwrap();
    let locale = Locale::from("en-AU");
    let _ = OverridesLoaded::from((&locale, dir.path()));

    let mut app = os_menu_app();
    app.world_mut().spawn(ResolvedLocale(locale));
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().run_schedule(Startup);

    let world = app.world_mut();
    let mut titles = world
        .query_filtered::<&Submenu, With<LocalizedSubmenu>>()
        .iter(world)
        .map(|submenu| submenu.title.clone())
        .collect::<Vec<_>>();
    titles.sort();
    assert_eq!(
        titles,
        vec![
            "Custom Edit",
            "Custom File",
            "Custom Help",
            "Custom View",
            "Custom Window",
        ]
    );
}

#[test]
fn missing_commands_are_skipped_and_redundant_separators_collapse() {
    let mut app = os_menu_app();
    app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().run_schedule(Startup);

    let world = app.world_mut();
    let bar = world
        .query_filtered::<Entity, With<MenuBar>>()
        .single(world)
        .unwrap();
    let top_menus: Vec<Entity> = world.get::<Children>(bar).unwrap().iter().collect();
    for menu in top_menus {
        let Some(children) = world.get::<Children>(menu) else {
            continue;
        };
        let is_sep: Vec<bool> = children
            .iter()
            .map(|child| world.get::<Separator>(child).is_some())
            .collect();
        assert!(
            is_sep.first() != Some(&true),
            "menu must not start with separator"
        );
        assert!(
            is_sep.last() != Some(&true),
            "menu must not end with separator"
        );
        assert!(
            !is_sep.windows(2).any(|pair| pair == [true, true]),
            "menu must not contain consecutive separators"
        );
    }
}

#[test]
fn command_menu_selection_emits_command_invocation() {
    let mut app = os_menu_app();
    app.world_mut().run_schedule(PreStartup);
    let command = app
        .world_mut()
        .spawn(CommandDefinition {
            id: "terminal_next".into(),
            label: "Next Terminal".into(),
            group: "Terminal".into(),
            ..Default::default()
        })
        .id();

    app.world_mut().write_message(Selection(command));
    app.world_mut().run_schedule(Update);

    let invocations = app
        .world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        invocations,
        vec![CommandInvocation::from((
            Entity::PLACEHOLDER,
            "terminal_next"
        ))]
    );
}

#[test]
fn startup_menu_bar_routes_command_events_and_wakes_job_wake() {
    let mut app = os_menu_app();
    let (job_wake, wakes) = JobWake::channel(16);
    app.insert_resource(job_wake);
    app.world_mut().run_schedule(PreStartup);
    app.world_mut().spawn(CommandDefinition {
        id: "browser_reload".into(),
        label: "Reload".into(),
        group: "Browser > Navigation".into(),
        ..Default::default()
    });
    app.world_mut().run_schedule(Startup);
    app.world_mut().run_schedule(PreUpdate);
    app.world_mut().run_schedule(PreUpdate);

    let sender = app.world().resource::<EventSender>().clone();
    let _ = sender.send("browser_reload".into());
    assert_eq!(wakes.try_iter().count(), 1);

    app.world_mut().run_schedule(Update);
    let invocations = Driver(&mut app).drain_messages::<CommandInvocation>();
    assert_eq!(
        invocations,
        vec![CommandInvocation::from((
            Entity::PLACEHOLDER,
            "browser_reload"
        ))]
    );
    let world = app.world_mut();
    let state = world.query::<&OsMenuState>().single(world).unwrap();
    assert!(state.last_menu_command_at.is_some());
}

#[test]
fn close_menu_selection_emits_hide_windows_request() {
    let mut app = os_menu_app();
    app.world_mut().run_schedule(PreStartup);
    let close = app.world_mut().spawn(HideWindowsMenuEntry).id();

    app.world_mut().write_message(Selection(close));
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
    let mut app = os_menu_app();
    app.world_mut().run_schedule(PreStartup);
    let quit = app.world_mut().spawn(QuitAppMenuEntry).id();

    app.world_mut().write_message(Selection(quit));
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
        .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("vmux://terminal".to_string())));
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn delayed_window_close_request_after_hosted_page_open_is_suppressed() {
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
        .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let window = app.world_mut().spawn(Window::default()).id();
    {
        let world = app.world_mut();
        let mut state = world.query::<&mut OsMenuState>();
        state.single_mut(world).unwrap().last_hosted_page_open_at =
            Some(Instant::now() - Duration::from_millis(1000));
    }
    app.world_mut()
        .resource_mut::<Messages<WindowCloseRequested>>()
        .write(WindowCloseRequested { window });

    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<Window>(window).unwrap().visible);
}

#[test]
fn close_menu_item_disabled_when_all_windows_hidden() {
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
        .add_message::<OpenRequest>()
        .add_message::<WindowCloseRequested>();
    app.world_mut().run_schedule(PreStartup);

    let desktop = app.world_mut().spawn(Window::default()).id();
    app.world_mut()
        .spawn((Window::default(), vmux_contract::TuiWindow));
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
    let mut app = os_menu_app();
    app.add_message::<CloseRequest>()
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
    app.insert_resource(bevy_winit::WinitSettings::default())
        .insert_resource(MessageLoopWake::default())
        .add_message::<vmux_input::PointerUpdated>()
        .add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            StatesPlugin,
            vmux_app::VmuxEcsPlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            vmux_ecs::AsyncRuntimePlugin::default(),
            vmux_setting::SettingPlugin,
            MenuPlugin,
            NativeMenuPlugin,
            CommandPlugin::default(),
            OsMenuPlugin,
            crate::runtime::RuntimePlugin,
        ));
    app.world_mut()
        .spawn(vmux_setting::SystemAppearance::default());
    app.update();

    let quit = app.world_mut().spawn(QuitAppMenuEntry).id();
    app.world_mut().write_message(Selection(quit));
    app.update();

    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

#[test]
fn exit_guards_stop_power_mode_updates_on_app_exit() {
    let custom = bevy_winit::WinitSettings {
        focused_mode: bevy_winit::UpdateMode::reactive_low_power(Duration::from_secs(99)),
        unfocused_mode: bevy_winit::UpdateMode::reactive_low_power(Duration::from_secs(99)),
    };
    let mut app = App::new();
    app.insert_resource(custom.clone())
        .insert_resource(MessageLoopWake::default())
        .add_message::<vmux_input::PointerUpdated>()
        .add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            StatesPlugin,
            vmux_ecs::AsyncRuntimePlugin::default(),
            crate::runtime::RuntimePlugin,
        ));
    #[cfg(target_os = "macos")]
    app.world_mut()
        .spawn(vmux_setting::SystemAppearance::default());
    app.world_mut().spawn(Window {
        visible: true,
        focused: true,
        ..Default::default()
    });
    app.world_mut().write_message(AppExit::Success);
    app.update();

    assert_eq!(app.should_exit(), Some(AppExit::Success));
    let settings = app.world().resource::<bevy_winit::WinitSettings>();
    assert_eq!(settings.focused_mode, custom.focused_mode);
    assert_eq!(settings.unfocused_mode, custom.unfocused_mode);
}
