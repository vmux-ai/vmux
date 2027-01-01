use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use fallback::DesktopPlatformPlugin;
#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    FallbackDeepLinkPlugin as DeepLinkPlatformPlugin,
    FallbackSurfacePlugin as SurfacePlatformPlugin,
};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use fallback::{
    FallbackMenuPlugin as MenuPlatformPlugin, FallbackRuntimePlugin as RuntimePlatformPlugin,
};
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) use fallback::{MIN_FOREGROUND_CEF_WAKE_INTERVAL, STARTS_HIDDEN_FOR_NATIVE_GLASS};
pub(crate) use fullscreen::WindowFullscreenPlatformPlugin;
#[cfg(target_os = "linux")]
pub use linux::DesktopPlatformPlugin;
#[cfg(target_os = "linux")]
pub(crate) use linux::{MIN_FOREGROUND_CEF_WAKE_INTERVAL, STARTS_HIDDEN_FOR_NATIVE_GLASS};
#[cfg(target_os = "macos")]
pub use macos::DesktopPlatformPlugin;
#[cfg(all(target_os = "macos", test))]
pub(crate) use macos::EditMenuEnabled;
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    MIN_FOREGROUND_CEF_WAKE_INTERVAL, MacosDeepLinkPlugin as DeepLinkPlatformPlugin,
    MacosMenuPlugin as MenuPlatformPlugin, MacosRuntimePlugin as RuntimePlatformPlugin,
    MacosSurfacePlugin as SurfacePlatformPlugin, STARTS_HIDDEN_FOR_NATIVE_GLASS,
};
#[cfg(target_os = "windows")]
pub use windows::DesktopPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::{
    MIN_FOREGROUND_CEF_WAKE_INTERVAL, STARTS_HIDDEN_FOR_NATIVE_GLASS,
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
            home_dir: vmux_path::UserHome::try_from(())
                .ok()
                .map(|home| PathBuf::from(home).to_string_lossy().into_owned()),
            ..Self::default()
        };
        for (key, value) in raw.0 {
            match key.as_str() {
                "VMUX_BACKGROUND" => {
                    config.background =
                        crate::window::BackgroundLaunch::from(Some(value.as_str())).0;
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

pub struct BeforePanicHook;

pub struct AfterPanicHook;

pub(crate) struct WindowAppId;

#[derive(Clone, Copy)]
pub(crate) struct WindowFocused(pub(crate) bool);

pub(crate) struct PlatformCtrlCPlugin;

impl Plugin for PlatformCtrlCPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(any(unix, windows))]
        app.add_plugins(bevy_app::TerminalCtrlCHandlerPlugin);
        #[cfg(not(any(unix, windows)))]
        let _ = app;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MediaPermissionPromptRequest<'a> {
    pub(crate) title: &'a str,
    pub(crate) description: &'a str,
    pub(crate) allow_label: &'a str,
    pub(crate) block_label: &'a str,
    pub(crate) symbol: &'a str,
}

#[derive(Clone, Copy)]
pub(crate) struct MediaPermissionPromptOutcome(pub(crate) Option<bool>);
