use bevy_app::PluginGroupBuilder;
use bevy_app::prelude::*;
use bevy_state::app::StatesPlugin;

pub use bookmark_defaults::BookmarkDefaultsSyncPlugin;
pub use boot_status::BootStatusPlugin;
pub use deep_link::{DeepLinkPlugin, ExternalUrlOpened, PendingDeepLink};
pub use launch::{
    AppIdentityConfig, CefLayoutQuery, CefRuntimeLayout, DesktopRuntimeConfig, LaunchArgv,
};
pub use os_menu::OsMenuPlugin;
pub use permission::PermissionsPlugin;
pub use platform::{AfterPanicHook, BeforePanicHook, DesktopEnvConfig, DesktopPlatformPlugin};
pub use plugin::DesktopPluginGroup;
pub use relaunch::RelaunchPlugin;
#[cfg(feature = "tray")]
pub use runtime::QuitRequest;
pub use runtime::{HideAllWindowsRequest, RuntimePlugin, ShowAllWindowsRequest, WakePolicy};
pub use sdk_host::{
    DESKTOP_APP_ID, DesktopSdkHostPlugin, DesktopSdkHostSet, INSPECT_OVERLAY_HOTKEY_ID,
};
pub use window::WindowPlugin;

#[cfg(test)]
mod archive_tests;
mod bookmark_defaults;
mod boot_status;
#[cfg(any(feature = "recording", feature = "screenshots"))]
mod capture;
#[cfg(all(feature = "recording", feature = "tray"))]
mod capture_tray;
mod deep_link;
#[cfg(any(
    not(feature = "recording"),
    not(feature = "screenshots"),
    not(feature = "updater")
))]
mod disabled_features;
mod launch;
mod os_menu;
mod permission;
mod platform;
mod plugin;
mod relaunch;
mod runtime;
mod sdk_host;
#[cfg(feature = "tray")]
mod tray;
#[cfg(feature = "updater")]
pub mod updater;
mod window;

struct DesktopCorePlugins;

impl PluginGroup for DesktopCorePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(bevy_app::PanicHandlerPlugin)
            .add(bevy_log::LogPlugin::default())
            .add(bevy_app::TaskPoolPlugin::default())
            .add(bevy_time::TimePlugin)
            .add(bevy_transform::TransformPlugin)
            .add(bevy_input::InputPlugin)
            .add(bevy_window::WindowPlugin::default())
            .add(bevy_a11y::AccessibilityPlugin)
            .add(platform::PlatformCtrlCPlugin)
            .add(bevy_asset::AssetPlugin::default())
            .add(bevy_winit::WinitPlugin::default())
            .add(StatesPlugin)
    }
}

pub struct VmuxDesktopPlugin;

impl Plugin for VmuxDesktopPlugin {
    fn build(&self, app: &mut App) {
        let diagnostics = vmux_window::DiagnosticsConfig::default();
        let winit_settings = bevy_winit::WinitSettings::from(vmux_window::ReactiveWakeRequest {
            policy: vmux_window::ReactiveWakePolicy::DEFAULT,
            mode: vmux_window::ReactiveWakeMode::FOREGROUND,
        });
        app.insert_resource(winit_settings)
            .insert_resource(diagnostics.clone())
            .add_plugins((
                DesktopCorePlugins
                    .set(bevy_window::WindowPlugin::from(window::DesktopWindow(
                        false,
                    )))
                    .set(bevy_log::LogPlugin::from(&diagnostics)),
                vmux_window::DiagnosticsPlugin::new(vmux_window::DiagnosticsConfig {
                    install_log_plugin: false,
                    ..diagnostics
                }),
                vmux_app::DesktopAppPlugins,
                DesktopPluginGroup,
            ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::error::FallbackErrorHandler;
    use bevy_ecs::prelude::*;
    use bevy_ecs::schedule::{ScheduleLabel, Schedules};
    use bevy_window::{ExitCondition, MonitorSelection, WindowPosition};
    use vmux_app::account::AccountPlugin;
    use vmux_app::extension::ExtensionPlugin;
    use vmux_cef::prelude::{IpcPlugin, UiEventSystems, WebviewSet};
    use vmux_os::acl::AclPlugin;
    use vmux_os::autostart::AutostartPlugin;
    use vmux_os::crash::CrashPlugin;
    use vmux_os::notify::NotifyPlugin;
    use vmux_os::power::PowerPlugin;
    use vmux_os::shell::ShellPlugin;
    use vmux_os::update::UpdatePlugin;
    use vmux_window::dialog::DialogPlugin;
    use vmux_window::display::DisplayPlugin;
    use vmux_window::hotkey::HotkeyPlugin;
    use vmux_window::tray::TrayPlugin;

    fn cef_create_probe() {}

    #[test]
    fn primary_window_enables_ime_input() {
        let window = bevy_window::Window::from(window::DesktopWindow(false));

        assert!(window.ime_enabled);
    }

    #[test]
    fn primary_window_starts_hidden_when_native_glass_needs_backdrop_setup() {
        let window = bevy_window::Window::from(window::DesktopWindow(false));

        assert_eq!(
            window.visible,
            !cfg!(all(target_os = "macos", feature = "native-glass"))
        );
    }

    #[test]
    fn primary_window_defaults_to_centered_default_size() {
        let window = bevy_window::Window::from(window::DesktopWindow(false));

        assert!(matches!(
            window.position,
            WindowPosition::Centered(MonitorSelection::Primary)
        ));
        assert_eq!(
            window.resolution.physical_width(),
            window::DEFAULT_WINDOW_WIDTH
        );
        assert_eq!(
            window.resolution.physical_height(),
            window::DEFAULT_WINDOW_HEIGHT
        );
    }

    #[test]
    fn secondary_window_uses_system_positioning() {
        assert_eq!(
            bevy_window::Window::from(window::DesktopWindow(true)).position,
            WindowPosition::Automatic
        );
    }

    #[test]
    fn window_plugin_keeps_app_alive_after_last_window_closes() {
        let plugin = bevy_window::WindowPlugin::from(window::DesktopWindow(false));

        assert!(matches!(plugin.exit_condition, ExitCondition::DontExit));
        assert!(!plugin.close_when_requested);
    }

    fn ui_event_flush_probe() {}

    #[test]
    fn desktop_feature_update_schedule_is_acyclic() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            let mut desktop_plugins = vmux_app::DesktopAppPlugins
                .build()
                .disable::<vmux_browser::BrowserPlugin>()
                .set(ExtensionPlugin { host: false });
            if !feature_flags {
                desktop_plugins = desktop_plugins.set(AccountPlugin {
                    feature_flags: false,
                    ..Default::default()
                });
            }
            app.add_plugins(
                DesktopCorePlugins
                    .build()
                    .disable::<bevy_winit::WinitPlugin>(),
            )
            .add_plugins(IpcPlugin)
            .add_plugins(desktop_plugins)
            .add_message::<HideAllWindowsRequest>()
            .add_plugins((WindowPlugin, vmux_browser::BrowserSchedulePlugin))
            .add_systems(
                Update,
                (
                    ui_event_flush_probe.in_set(UiEventSystems::Flush),
                    cef_create_probe.in_set(WebviewSet::CreateAndResize),
                ),
            );
            for label in [
                ScheduleLabel::intern(&First),
                ScheduleLabel::intern(&PreUpdate),
                ScheduleLabel::intern(&Update),
                ScheduleLabel::intern(&PostUpdate),
                ScheduleLabel::intern(&Last),
            ] {
                let mut schedule = app
                    .world_mut()
                    .resource_mut::<Schedules>()
                    .remove(label)
                    .expect("desktop schedule is registered");
                let result = schedule.initialize(app.world_mut()).map(|_| ());
                let result = result.map_err(|error| error.to_string(schedule.graph(), app.world()));
                assert!(
                    result.is_ok(),
                    "{label:?} must initialize without a cycle (feature_flags={feature_flags}): {result:?}"
                );
            }
        }
    }

    #[test]
    fn desktop_profile_composes_without_duplicate_plugin_panics() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            let mut desktop_plugins = vmux_app::DesktopAppPlugins
                .build()
                .disable::<vmux_browser::BrowserPlugin>()
                .set(ExtensionPlugin { host: false });
            if !feature_flags {
                desktop_plugins = desktop_plugins.set(AccountPlugin {
                    feature_flags: false,
                    ..Default::default()
                });
            }
            app.add_plugins(
                DesktopCorePlugins
                    .build()
                    .disable::<bevy_winit::WinitPlugin>()
                    .disable::<bevy_log::LogPlugin>(),
            )
            .add_plugins(IpcPlugin)
            .add_plugins(desktop_plugins)
            .add_plugins(DesktopPluginGroup);
            assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
            assert!(app.world().contains_resource::<FallbackErrorHandler>());
            assert!(app.is_plugin_added::<vmux_agent::AcpPlugin>());
            assert!(app.is_plugin_added::<vmux_mcp::McpPlugin>());
            assert!(app.is_plugin_added::<vmux_mcp::McpRegistryPlugin>());
            assert!(app.is_plugin_added::<DesktopSdkHostPlugin>());
            assert!(app.is_plugin_added::<DialogPlugin>());
            assert!(app.is_plugin_added::<DisplayPlugin>());
            assert!(app.is_plugin_added::<HotkeyPlugin>());
            assert!(app.is_plugin_added::<ShellPlugin>());
            assert!(app.is_plugin_added::<vmux_flag::FlagPlugin>());
            assert!(app.is_plugin_added::<vmux_inspect::InspectOverlayPlugin>());
            assert!(app.is_plugin_added::<vmux_window::WindowStatePlugin>());
            assert!(app.is_plugin_added::<vmux_window::WindowFileDropPlugin>());
            assert!(app.is_plugin_added::<PowerPlugin>());
            assert!(app.is_plugin_added::<AclPlugin>());
            assert!(app.is_plugin_added::<CrashPlugin>());
            assert!(app.is_plugin_added::<AutostartPlugin>());
            assert!(app.is_plugin_added::<UpdatePlugin>());
            assert!(app.is_plugin_added::<NotifyPlugin>());
            assert!(app.is_plugin_added::<TrayPlugin>());
            let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
            for label in [
                PreStartup.intern(),
                Startup.intern(),
                First.intern(),
                PreUpdate.intern(),
                Update.intern(),
                PostUpdate.intern(),
                Last.intern(),
            ] {
                if let Some(mut schedule) = schedules.remove(label) {
                    let initialized = schedule.initialize(app.world_mut());
                    assert!(
                        initialized.is_ok(),
                        "desktop schedule {label:?} must initialize cleanly (feature_flags={feature_flags}): {:?}",
                        initialized.err()
                    );
                }
            }
        }
    }
}
