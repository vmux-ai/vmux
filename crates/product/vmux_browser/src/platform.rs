use std::process::Command;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, CefPlugin};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use fallback::FallbackBrowserPlugin;
#[cfg(target_os = "linux")]
use linux::LinuxBrowserPlugin;
#[cfg(target_os = "macos")]
use macos::MacosBrowserPlugin;
#[cfg(target_os = "windows")]
use windows::WindowsBrowserPlugin;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_codec;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod win32_codec;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) type Host = fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) type Host = linux::Host;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Host;
#[cfg(target_os = "windows")]
pub(crate) type Host = windows::Host;

pub(crate) trait BrowserPlatform {
    fn configure_cef_plugin(plugin: CefPlugin) -> CefPlugin;

    fn install_host_focus(app: &mut App);

    fn install_page_backend(app: &mut App);

    fn windowed_view_matches_window(browsers: &Browsers, owner: Entity, host: Entity) -> bool;

    fn supports_auth_modal() -> bool;

    fn external_open_command(url: &str) -> Command;
}

pub(crate) struct BrowserPlatformPlugin;

impl Plugin for BrowserPlatformPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(target_os = "macos")]
        app.add_plugins(MacosBrowserPlugin);
        #[cfg(target_os = "windows")]
        app.add_plugins(WindowsBrowserPlugin);
        #[cfg(target_os = "linux")]
        app.add_plugins(LinuxBrowserPlugin);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        app.add_plugins(FallbackBrowserPlugin);
    }
}
