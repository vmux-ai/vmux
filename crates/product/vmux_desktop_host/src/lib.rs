#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;
use bevy::window::{
    CompositeAlphaMode, ExitCondition, MonitorSelection, Window as NativeWindow,
    WindowPlugin as BevyWindowPlugin, WindowPosition, WindowResolution,
};

pub use boot_status::BootStatusPlugin;
pub use os_menu::OsMenuPlugin;
pub use permission::PermissionsPlugin;
pub use relaunch::RelaunchPlugin;
pub use runtime::{HideAllWindowsRequest, RuntimePlugin, WakePolicy};
#[cfg(feature = "tray")]
pub use runtime::{QuitRequest, ShowAllWindowsRequest};
pub use window::WindowPlugin;

mod boot_status;
mod driver;
#[cfg(all(target_os = "macos", feature = "native-glass"))]
mod glass;
#[cfg(target_os = "macos")]
mod macos;
mod os_menu;
mod permission;
mod relaunch;
mod runtime;
#[cfg(all(target_os = "macos", feature = "native-glass"))]
mod splash;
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

pub struct DesktopHostPluginGroup;

impl PluginGroup for DesktopHostPluginGroup {
    fn build(self) -> PluginGroupBuilder {
        #[allow(unused_mut)]
        let mut builder = PluginGroupBuilder::start::<Self>()
            .add(WindowPlugin)
            .add(BootStatusPlugin)
            .add(RuntimePlugin)
            .add(PermissionsPlugin)
            .add(OsMenuPlugin)
            .add(RelaunchPlugin);

        #[cfg(all(target_os = "macos", feature = "native-glass"))]
        {
            builder = builder.add(glass::GlassPlugin).add(splash::SplashPlugin);
        }

        builder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
