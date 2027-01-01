use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;

use crate::runtime::{HideAllWindowsRequest, QuitRequest, ShowAllWindowsRequest};
#[cfg(test)]
use vmux_command::CommandRuntimePlugin;
use vmux_command::{
    CommandDefinition, CommandInvocation, CommandMessageBinding, ReadCommandRequests,
    ResolvedLocale,
};
use vmux_contract::team::User;
#[cfg(test)]
use vmux_i18n::OverridesLoaded;
use vmux_i18n::{Locale, LocalizedText};
use vmux_window::menu::MenuSet;
use vmux_window::tray::{
    TrayConfig, TrayIconData, TrayItem, TrayItemSelected, TrayItemUpdate, WindowTrayPlugin,
    WindowTraySet,
};

const ITEM_BUILD_INFO: &str = "tray_build_info";
const ITEM_TOGGLE: &str = "tray_toggle_windows";
const ITEM_QUIT: &str = "tray_quit";

pub(crate) struct TrayPlugin;

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WindowTrayPlugin::default())
            .add_message::<ToggleWindowsRequest>()
            .add_systems(
                Startup,
                configure
                    .after(vmux_setting::SettingsLoadSet)
                    .before(WindowTraySet::Setup),
            )
            .add_systems(
                Update,
                forward_selection
                    .in_set(MenuSet::Dispatch)
                    .after(WindowTraySet::Dispatch),
            )
            .add_systems(Update, toggle_windows.in_set(ReadCommandRequests))
            .add_systems(
                Update,
                sync_menu_state
                    .after(crate::runtime::ShowAllWindowsSet)
                    .before(WindowTraySet::Apply),
            );
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalizedTrayItem(pub(crate) &'static str);

#[derive(Component, Clone)]
pub(crate) struct DefaultTrayIcon {
    pub(crate) data: TrayIconData,
    pub(crate) template: bool,
}

#[vmux_manifest::command::command(decode, ITEM_TOGGLE)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct ToggleWindowsRequest;

#[derive(Component)]
struct DesktopTrayState {
    last_any_visible: Option<bool>,
    last_locale: Locale,
}

fn configure(locales: Query<&ResolvedLocale>, mut commands: Commands) {
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    let non_release = env!("VMUX_BUILD_PROFILE") != "release";
    let profile_id = vmux_profile::Profile::current().id().to_owned();
    let build_label = if profile_id == "personal" {
        env!("VMUX_BUILD_TITLE").to_string()
    } else {
        format!("{} · {profile_id}", env!("VMUX_BUILD_TITLE"))
    };
    let tooltip = if non_release {
        build_label.clone()
    } else {
        vmux_profile::Product::NAME.to_string()
    };
    let icon = TrayIconData {
        png: vmux_profile::Product::TRAY_ICON.into(),
        ..Default::default()
    };
    let config = TrayConfig {
        tooltip,
        icon: icon.clone(),
        icon_as_template: true,
        ..Default::default()
    };
    commands.spawn((Name::new("Tray config"), config));
    if non_release {
        commands.spawn((
            Name::new("Tray item build info"),
            TrayItem {
                id: ITEM_BUILD_INFO.into(),
                label: build_label,
                enabled: false,
                separator_before: false,
                order: 0,
            },
        ));
    }
    let toggle = TrayItem {
        id: ITEM_TOGGLE.into(),
        label: String::from(LocalizedText(&locale, "tray-close-window")),
        enabled: true,
        separator_before: non_release,
        order: 1,
    };
    commands.spawn((
        Name::new("Tray item toggle"),
        toggle,
        CommandDefinition {
            id: ITEM_TOGGLE.into(),
            label: "Toggle Window".into(),
            group: "Tray".into(),
            hidden: true,
            ..Default::default()
        },
        CommandMessageBinding::<ToggleWindowsRequest>::default(),
    ));
    commands.spawn((
        Name::new("Tray item quit"),
        TrayItem {
            id: ITEM_QUIT.into(),
            label: String::from(LocalizedText(&locale, "tray-quit")),
            enabled: true,
            separator_before: true,
            order: 5,
        },
        LocalizedTrayItem("tray-quit"),
        CommandDefinition {
            id: ITEM_QUIT.into(),
            label: "Quit".into(),
            group: "Tray".into(),
            hidden: true,
            ..Default::default()
        },
        CommandMessageBinding::<QuitRequest>::default(),
    ));
    commands.spawn((
        Name::new("Desktop tray state"),
        DesktopTrayState {
            last_any_visible: None,
            last_locale: locale,
        },
        DefaultTrayIcon {
            data: icon,
            template: true,
        },
    ));
}

fn forward_selection(
    mut selections: MessageReader<TrayItemSelected>,
    users: Query<Entity, With<User>>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let caller = users.iter().next().unwrap_or(Entity::PLACEHOLDER);
    for selection in selections.read() {
        invocations.write(CommandInvocation::from((caller, selection.id.clone())));
    }
}

fn toggle_windows(
    mut requests: MessageReader<ToggleWindowsRequest>,
    windows: Query<&Window>,
    mut hide_windows: MessageWriter<HideAllWindowsRequest>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
) {
    for _ in requests.read() {
        if windows.iter().any(|window| window.visible) {
            hide_windows.write(HideAllWindowsRequest);
        } else {
            show_windows.write(ShowAllWindowsRequest);
        }
    }
}

fn sync_menu_state(
    mut state: Single<&mut DesktopTrayState>,
    windows: Query<&Window>,
    localized_items: Query<(&TrayItem, &LocalizedTrayItem)>,
    locales: Query<Ref<ResolvedLocale>>,
    mut updates: MessageWriter<TrayItemUpdate>,
) {
    let Some(locale) = locales.iter().next() else {
        return;
    };
    let any_visible = windows.iter().any(|window| window.visible);
    if state.last_any_visible == Some(any_visible) && !locale.is_changed() {
        return;
    }
    state.last_any_visible = Some(any_visible);
    state.last_locale.clone_from(&locale.0);
    let toggle_key = if any_visible {
        "tray-close-window"
    } else {
        "tray-open-window"
    };
    updates.write(TrayItemUpdate {
        id: ITEM_TOGGLE.into(),
        label: Some(String::from(LocalizedText(&locale.0, toggle_key))),
        enabled: None,
    });
    for (item, message_id) in &localized_items {
        updates.write(TrayItemUpdate {
            id: item.id.clone(),
            label: Some(String::from(LocalizedText(&locale.0, message_id.0))),
            enabled: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn toggle_label_reflects_visibility() {
        for (visible, locale_tag, expected) in [
            (true, "en-US", "Close Window"),
            (false, "en-US", "Open Window"),
            (false, "ja", "ウインドウを開く"),
        ] {
            let locale = Locale::from(locale_tag);
            let mut app = App::new();
            app.add_message::<TrayItemUpdate>()
                .add_systems(Update, sync_menu_state);
            app.world_mut().spawn(ResolvedLocale(locale.clone()));
            app.world_mut().spawn(Window {
                visible,
                ..Default::default()
            });
            app.world_mut().spawn(DesktopTrayState {
                last_any_visible: None,
                last_locale: locale,
            });
            app.world_mut().run_schedule(Update);
            let updates: Vec<_> = app
                .world_mut()
                .resource_mut::<Messages<TrayItemUpdate>>()
                .drain()
                .collect();
            assert!(updates.iter().any(|update| {
                update.id == ITEM_TOGGLE && update.label.as_deref() == Some(expected)
            }));
        }
    }

    #[test]
    fn tray_menu_uses_custom_ftl_overrides_from_resolved_locale() {
        let dir = vmux_test::TempDir::new("vmux-desktop-tray").unwrap();
        dir.write_file(
            "en-NZ.ftl",
            "tray-open-window = Custom Open\ntray-quit = Custom Quit\n",
        )
        .unwrap();
        let locale = Locale::from("en-NZ");
        let _ = OverridesLoaded::from((&locale, dir.path()));

        let mut app = App::new();
        app.add_message::<TrayItemUpdate>()
            .add_systems(Update, sync_menu_state);
        app.world_mut().spawn(ResolvedLocale(locale.clone()));
        app.world_mut().spawn((
            TrayItem {
                id: ITEM_QUIT.into(),
                label: "Quit".into(),
                enabled: true,
                separator_before: false,
                order: 5,
            },
            LocalizedTrayItem("tray-quit"),
        ));
        app.world_mut().spawn(DesktopTrayState {
            last_any_visible: None,
            last_locale: locale,
        });

        app.world_mut().run_schedule(Update);

        let updates = vmux_test::Driver(&mut app).drain_messages::<TrayItemUpdate>();
        assert!(updates.iter().any(|update| {
            update.id == ITEM_TOGGLE && update.label.as_deref() == Some("Custom Open")
        }));
        assert!(updates.iter().any(|update| {
            update.id == ITEM_QUIT && update.label.as_deref() == Some("Custom Quit")
        }));
    }

    #[test]
    fn configure_keeps_compact_tray_icon_and_build_info_for_non_release_builds() {
        let mut app = App::new();
        app.add_systems(Startup, configure);
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        app.update();

        let config = app
            .world_mut()
            .query::<&TrayConfig>()
            .single(app.world())
            .expect("single TrayConfig")
            .clone();
        let mut items = app.world_mut().query::<&TrayItem>();
        let items: Vec<TrayItem> = items.iter(app.world()).cloned().collect();
        let build_info = items.iter().find(|item| item.id == ITEM_BUILD_INFO);
        let toggle = items.iter().find(|item| item.id == ITEM_TOGGLE).unwrap();

        assert_eq!(config.title, None);
        if env!("VMUX_BUILD_PROFILE") == "release" {
            assert!(build_info.is_none());
            assert!(!toggle.separator_before);
        } else {
            assert!(config.tooltip.contains(env!("VMUX_BUILD_TITLE")));
            let info = build_info.expect("non-release tray must include build info header");
            assert!(!info.enabled);
            assert!(info.label.contains(env!("VMUX_BUILD_TITLE")));
            assert!(toggle.separator_before);
        }
    }

    #[test]
    fn tray_selection_routes_through_typed_command_messages() {
        let mut app = App::new();
        app.add_plugins(CommandRuntimePlugin)
            .add_message::<TrayItemSelected>()
            .add_message::<ToggleWindowsRequest>()
            .add_message::<HideAllWindowsRequest>()
            .add_message::<ShowAllWindowsRequest>()
            .add_message::<QuitRequest>()
            .add_systems(Startup, configure)
            .add_systems(
                Update,
                forward_selection.in_set(vmux_command::WriteCommandRequests),
            )
            .add_systems(Update, toggle_windows.in_set(ReadCommandRequests));
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));

        let window = app
            .world_mut()
            .spawn(Window {
                visible: true,
                ..Default::default()
            })
            .id();
        app.update();

        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_TOGGLE.to_string(),
        });
        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_QUIT.to_string(),
        });
        app.update();

        assert_eq!(
            vmux_test::Driver(&mut app)
                .drain_messages::<HideAllWindowsRequest>()
                .len(),
            1
        );
        assert_eq!(
            vmux_test::Driver(&mut app)
                .drain_messages::<QuitRequest>()
                .len(),
            1
        );

        app.world_mut()
            .get_mut::<Window>(window)
            .expect("window")
            .visible = false;
        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_TOGGLE.to_string(),
        });
        app.update();

        assert_eq!(
            vmux_test::Driver(&mut app)
                .drain_messages::<ShowAllWindowsRequest>()
                .len(),
            1
        );
    }
}
