use std::path::PathBuf;
use std::time::Duration;

use bevy_app::PluginGroupBuilder;
use bevy_ecs::prelude::{Entity, Resource};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use fallback::{DesktopPlatformPlugin, Host};
#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    FallbackDeepLinkPlugin as DeepLinkPlatformPlugin,
    FallbackSurfacePlugin as SurfacePlatformPlugin,
};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use fallback::{
    FallbackMenuPlugin as MenuPlatformPlugin, FallbackRuntimePlugin as RuntimePlatformPlugin,
};
pub(crate) use fullscreen::WindowFullscreenPlatformPlugin;
#[cfg(target_os = "linux")]
pub use linux::{DesktopPlatformPlugin, Host};
#[cfg(all(target_os = "macos", test))]
pub(crate) use macos::EditMenuHandles;
#[cfg(target_os = "macos")]
pub use macos::{DesktopPlatformPlugin, Host};
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    MacosDeepLinkPlugin as DeepLinkPlatformPlugin, MacosMenuPlugin as MenuPlatformPlugin,
    MacosRuntimePlugin as RuntimePlatformPlugin, MacosSurfacePlugin as SurfacePlatformPlugin,
};
#[cfg(target_os = "windows")]
pub use windows::{DesktopPlatformPlugin, Host};
#[cfg(target_os = "windows")]
pub(crate) use windows::{
    WindowsMenuPlugin as MenuPlatformPlugin, WindowsRuntimePlugin as RuntimePlatformPlugin,
};

#[cfg(not(target_os = "macos"))]
mod fallback;
mod fullscreen;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopEnvConfig {
    pub background: bool,
    pub app_id: Option<String>,
    pub cef_path: Option<String>,
    pub ld_library_path: Option<String>,
    pub xdg_data_home: Option<String>,
    pub local_app_data: Option<String>,
    pub home_dir: Option<String>,
    pub background_wallpaper: Option<String>,
    pub update_public_key: Option<String>,
    pub test_env_present: bool,
}

pub(crate) struct ProcessDesktopEnv(pub(crate) Vec<(String, String)>);

impl From<ProcessDesktopEnv> for DesktopEnvConfig {
    fn from(raw: ProcessDesktopEnv) -> Self {
        let mut config = Self {
            home_dir: vmux_path::UserHome::current()
                .map(|home| PathBuf::from(home).to_string_lossy().into_owned()),
            ..Self::default()
        };
        for (key, value) in raw.0 {
            match key.as_str() {
                "VMUX_BACKGROUND" => {
                    config.background =
                        crate::window::DesktopWindow::background_enabled_for(Some(&value));
                }
                "VMUX_APP_ID" => config.app_id = Some(value),
                "CEF_PATH" => config.cef_path = Some(value),
                "LD_LIBRARY_PATH" => config.ld_library_path = Some(value),
                "XDG_DATA_HOME" => config.xdg_data_home = Some(value),
                "LOCALAPPDATA" => config.local_app_data = Some(value),
                "VMUX_BACKGROUND_WALLPAPER" => {
                    if !value.is_empty() {
                        config.background_wallpaper = Some(value);
                    }
                }
                "VMUX_UPDATE_PUBLIC_KEY" => config.update_public_key = Some(value),
                "VMUX_TEST" => config.test_env_present = true,
                _ => {}
            }
        }
        config
    }
}

pub trait DesktopEntry {
    fn before_panic_hook();

    fn after_panic_hook();
}

pub(crate) trait DesktopPlatform {
    const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration;
    const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool;

    fn read_env_config() -> DesktopEnvConfig;

    fn background_enabled() -> bool {
        Self::read_env_config().background
    }

    fn window_app_id() -> Option<String>;

    fn focus_window(window_entity: Entity) -> bool;

    fn add_ctrl_c_handler(group: PluginGroupBuilder) -> PluginGroupBuilder {
        #[cfg(any(unix, windows))]
        {
            group.add(bevy_app::TerminalCtrlCHandlerPlugin)
        }
        #[cfg(not(any(unix, windows)))]
        {
            group
        }
    }

    fn prompt_media_permission(
        title: &str,
        description: &str,
        allow_label: &str,
        block_label: &str,
        symbol: &str,
    ) -> Option<bool>;
}
