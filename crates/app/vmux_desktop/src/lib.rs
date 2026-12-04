#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

use bevy::prelude::*;
use bevy::window::{
    CompositeAlphaMode, ExitCondition, MonitorSelection, Window as NativeWindow,
    WindowPlugin as BevyWindowPlugin, WindowPosition, WindowResolution,
};

pub use boot_status::BootStatusPlugin;
pub use os_menu::OsMenuPlugin;
pub use permission::PermissionsPlugin;
pub use plugin::DesktopPluginGroup;
pub use relaunch::RelaunchPlugin;
pub use runtime::{HideAllWindowsRequest, RuntimePlugin, WakePolicy};
#[cfg(feature = "tray")]
pub use runtime::{QuitRequest, ShowAllWindowsRequest};
pub use window::WindowPlugin;

#[cfg(test)]
mod archive_tests;
mod boot_status;
#[cfg(any(feature = "recording", feature = "screenshots"))]
mod capture;
#[cfg(any(
    not(feature = "recording"),
    not(feature = "screenshots"),
    not(feature = "updater")
))]
mod disabled_features;
mod driver;
#[cfg(all(target_os = "macos", feature = "native-glass"))]
mod glass;
#[cfg(target_os = "macos")]
mod macos;
mod os_menu;
mod permission;
mod plugin;
mod relaunch;
mod runtime;
#[cfg(all(target_os = "macos", feature = "native-glass"))]
mod splash;
#[cfg(feature = "tray")]
mod tray;
#[cfg(feature = "updater")]
pub mod updater;
mod window;
#[cfg(target_os = "macos")]
mod window_input;
#[cfg(any(target_os = "macos", test))]
mod window_interaction;

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct DesktopHostIdentity {
    pub title: String,
    pub version: String,
}

impl Default for DesktopHostIdentity {
    fn default() -> Self {
        Self {
            title: vmux_profile::Product::name().to_string(),
            version: format!("v{}", env!("CARGO_PKG_VERSION")),
        }
    }
}

impl DesktopHostIdentity {
    pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
    pub const DEFAULT_WINDOW_HEIGHT: u32 = 800;

    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
        }
    }

    pub fn window_plugin(&self) -> BevyWindowPlugin {
        BevyWindowPlugin {
            primary_window: Some(self.window_config(false)),
            close_when_requested: false,
            exit_condition: ExitCondition::DontExit,
            ..default()
        }
    }

    pub fn window_config(&self, secondary: bool) -> NativeWindow {
        NativeWindow {
            title: self.title.clone(),
            transparent: true,
            composite_alpha_mode: CompositeAlphaMode::PostMultiplied,
            decorations: true,
            titlebar_shown: true,
            titlebar_transparent: true,
            titlebar_show_title: false,
            titlebar_show_buttons: false,
            movable_by_window_background: false,
            fullsize_content_view: true,
            resizable: true,
            ime_enabled: true,
            visible: !cfg!(all(target_os = "macos", feature = "native-glass")),
            position: if secondary {
                WindowPosition::Automatic
            } else {
                WindowPosition::Centered(MonitorSelection::Primary)
            },
            resolution: WindowResolution::new(
                Self::DEFAULT_WINDOW_WIDTH,
                Self::DEFAULT_WINDOW_HEIGHT,
            ),
            ..default()
        }
    }
}

pub struct VmuxPlugin;

impl Plugin for VmuxPlugin {
    fn build(&self, app: &mut App) {
        let identity = Self::identity();
        let window_plugin = identity.window_plugin();
        let winit_settings = WakePolicy::foreground(false, false);
        app.insert_resource(identity)
            .insert_resource(winit_settings)
            .add_plugins((
                DefaultPlugins.set(window_plugin).set(bevy::log::LogPlugin {
                    filter: "bevy_camera_controller=warn,dioxus_document=off".into(),
                    custom_layer: vmux_window::diagnostics::LogForward::file_layer,
                    fmt_layer: vmux_window::diagnostics::LogForward::stderr_layer,
                    ..default()
                }),
                vmux_app::VmuxPlugin::builder().desktop().build(),
                DesktopPluginGroup,
            ));
    }
}

impl VmuxPlugin {
    fn identity() -> DesktopHostIdentity {
        let version = match env!("VMUX_BUILD_PROFILE") {
            "local" | "dev" => {
                format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("VMUX_GIT_HASH"))
            }
            _ => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        DesktopHostIdentity::new(env!("VMUX_BUILD_TITLE"), version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::schedule::{ScheduleLabel, Schedules};

    fn cef_create_probe() {}

    #[test]
    fn primary_window_enables_ime_input() {
        let window = DesktopHostIdentity::default().window_config(false);

        assert!(window.ime_enabled);
    }

    #[test]
    fn primary_window_starts_hidden_when_native_glass_needs_backdrop_setup() {
        let window = DesktopHostIdentity::default().window_config(false);

        assert_eq!(
            window.visible,
            !cfg!(all(target_os = "macos", feature = "native-glass"))
        );
    }

    #[test]
    fn primary_window_defaults_to_centered_default_size() {
        let window = DesktopHostIdentity::default().window_config(false);

        assert!(matches!(
            window.position,
            WindowPosition::Centered(MonitorSelection::Primary)
        ));
        assert_eq!(
            window.resolution.physical_width(),
            DesktopHostIdentity::DEFAULT_WINDOW_WIDTH
        );
        assert_eq!(
            window.resolution.physical_height(),
            DesktopHostIdentity::DEFAULT_WINDOW_HEIGHT
        );
    }

    #[test]
    fn secondary_window_uses_system_positioning() {
        assert_eq!(
            DesktopHostIdentity::default().window_config(true).position,
            WindowPosition::Automatic
        );
    }

    #[test]
    fn window_plugin_keeps_app_alive_after_last_window_closes() {
        let plugin = DesktopHostIdentity::default().window_plugin();

        assert!(matches!(plugin.exit_condition, ExitCondition::DontExit));
        assert!(!plugin.close_when_requested);
    }

    #[test]
    fn desktop_feature_update_schedule_is_acyclic() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            app.add_plugins(DefaultPlugins.build().disable::<bevy::winit::WinitPlugin>())
                .add_plugins(bevy_cef::prelude::IpcPlugin)
                .add_plugins(
                    vmux_app::VmuxPlugin::builder()
                        .gallery(true)
                        .input(true)
                        .simulator(true)
                        .shortcut(true)
                        .feature_flags(feature_flags)
                        .build(),
                )
                .add_message::<HideAllWindowsRequest>()
                .add_plugins(WindowPlugin);
            vmux_browser::BrowserPlugin::configure_schedule(&mut app).add_systems(
                Update,
                cef_create_probe.in_set(bevy_cef::prelude::CefSystems::CreateAndResize),
            );
            let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
            let mut schedule = schedules.remove(Update).unwrap();

            let initialized = schedule.initialize(app.world_mut());
            assert!(
                initialized.is_ok(),
                "desktop update schedule must be acyclic (feature_flags={feature_flags}): {:?}",
                initialized.err()
            );
        }
    }

    #[test]
    fn desktop_profile_composes_without_duplicate_plugin_panics() {
        for feature_flags in [false, true] {
            let mut app = App::new();
            app.add_plugins(
                DefaultPlugins
                    .build()
                    .disable::<bevy::winit::WinitPlugin>()
                    .disable::<bevy::log::LogPlugin>(),
            )
            .add_plugins(bevy_cef::prelude::IpcPlugin)
            .add_plugins(
                vmux_app::VmuxPlugin::builder()
                    .desktop()
                    .browser(false)
                    .feature_flags(feature_flags)
                    .build(),
            )
            .add_plugins(DesktopPluginGroup);
            assert!(app.is_plugin_added::<vmux_acp::AcpPlugin>());
            assert!(app.is_plugin_added::<vmux_tool::ToolPlugin>());
            assert!(app.is_plugin_added::<vmux_tool::McpRegistryPlugin>());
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
