use std::process::Command;
use std::sync::Arc;

use bevy::prelude::*;
use bevy_cef::core::prelude::Responser;
use bevy_cef::prelude::{Browsers, CefPlugin, CustomSchemeProxy};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
use fallback::FallbackBrowserPlugin;
use favicon::{FaviconProxyPlugin, FaviconProxyRequest, FaviconProxySender};
#[cfg(target_os = "linux")]
use linux::LinuxBrowserPlugin;
#[cfg(target_os = "macos")]
use macos::MacosBrowserPlugin;
use map_tile::{MapTileProxyPlugin, MapTileProxySender, MapTileRequest};
#[cfg(target_os = "windows")]
use windows::WindowsBrowserPlugin;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod fallback;
pub(crate) mod favicon;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod map_tile;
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

pub(crate) trait SchemeProxy: Sized {
    type Sender;

    fn parse(request_url: &str) -> Result<Option<Self>, &'static str>;

    fn enqueue(self, sender: &Self::Sender, responser: Responser);

    fn handle_cef(url: &str, responser: Responser, sender: &Self::Sender) -> bool;
}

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
        app.add_plugins((FaviconProxyPlugin, MapTileProxyPlugin));
        let favicon = app.world().resource::<FaviconProxySender>().clone();
        let map_tile = app.world().resource::<MapTileProxySender>().clone();
        app.insert_resource(CustomSchemeProxy(Arc::new(move |url, responser| {
            FaviconProxyRequest::handle_cef(url, responser.clone(), &favicon)
                || MapTileRequest::handle_cef(url, responser, &map_tile)
        })));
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
