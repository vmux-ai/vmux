use std::process::Command;
use std::sync::Arc;

use bevy::prelude::*;
use bevy_cef::core::prelude::{NativeMouseButtons, Responser};
use bevy_cef::prelude::{Browsers, CefPlugin, CustomSchemeProxy, PointerButton};

use crate::present::WindowedFrameRect;
#[cfg(not(target_os = "macos"))]
use fallback::FallbackBrowserPlugin;
use favicon::{FaviconProxyPlugin, FaviconProxyRequest, FaviconProxySender};
#[cfg(target_os = "macos")]
use macos::MacosBrowserPlugin;
use map_tile::{MapTileProxyPlugin, MapTileProxySender, MapTileRequest};

#[cfg(not(target_os = "macos"))]
mod fallback;
pub(crate) mod favicon;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod map_tile;

#[cfg(not(target_os = "macos"))]
pub(crate) type Host = fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Host;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
pub(crate) enum CommandBarPointerEvent {
    Move {
        position: Vec2,
        buttons: NativeMouseButtons,
    },
    Button {
        position: Vec2,
        button: PointerButton,
        released: bool,
    },
}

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

    fn windowed_page_changed(previous: Vec2, current: Vec2) -> bool;

    fn windowed_page_edge_contains(point: Vec2, margin: f32) -> bool;

    fn windowed_page_contains_point(x_px: f32, y_px: f32) -> bool;

    fn command_bar_contains_point(x_px: f32, y_px: f32) -> bool;

    fn set_windowed_page_frames(frames: Vec<WindowedFrameRect>) -> Vec<WindowedFrameRect>;

    fn windowed_page_bounds() -> Option<WindowedFrameRect>;

    fn drain_command_bar_pointer_events() -> Vec<CommandBarPointerEvent>;

    fn queue_command_bar_pointer_move(x_px: f32, y_px: f32, buttons: NativeMouseButtons) -> bool;

    fn queue_command_bar_pointer_button(x_px: f32, y_px: f32, button: u8, released: bool) -> bool;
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
        #[cfg(not(target_os = "macos"))]
        app.add_plugins(FallbackBrowserPlugin);
    }
}
