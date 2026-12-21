use std::process::Command;

use bevy::prelude::*;
use bevy_cef::core::prelude::NativeMouseButtons;
use bevy_cef::prelude::{Browsers, CefPlugin};

use crate::platform::{BrowserPlatform, CommandBarPointerEvent};
use crate::present::WindowedFrameRect;

pub(crate) struct Host;

impl BrowserPlatform for Host {
    fn configure_cef_plugin(plugin: CefPlugin) -> CefPlugin {
        plugin
    }

    fn install_host_focus(_app: &mut App) {}

    fn install_page_backend(_app: &mut App) {}

    fn windowed_view_matches_window(browsers: &Browsers, owner: Entity, _host: Entity) -> bool {
        browsers.has_browser(owner) && browsers.is_windowed(&owner) == Some(true)
    }

    fn supports_auth_modal() -> bool {
        false
    }

    fn external_open_command(url: &str) -> Command {
        if cfg!(target_os = "windows") {
            let mut cmd = Command::new("rundll32.exe");
            cmd.args(["url.dll,FileProtocolHandler", url]);
            cmd
        } else {
            let mut cmd = Command::new("xdg-open");
            cmd.arg(url);
            cmd
        }
    }

    fn windowed_page_changed(_previous: Vec2, _current: Vec2) -> bool {
        false
    }

    fn windowed_page_edge_contains(_point: Vec2, _margin: f32) -> bool {
        false
    }

    fn windowed_page_contains_point(_x_px: f32, _y_px: f32) -> bool {
        false
    }

    fn command_bar_contains_point(_x_px: f32, _y_px: f32) -> bool {
        false
    }

    fn set_windowed_page_frames(mut frames: Vec<WindowedFrameRect>) -> Vec<WindowedFrameRect> {
        frames.clear();
        frames
    }

    fn windowed_page_bounds() -> Option<WindowedFrameRect> {
        None
    }

    fn drain_command_bar_pointer_events() -> Vec<CommandBarPointerEvent> {
        Vec::new()
    }

    fn queue_command_bar_pointer_move(
        _x_px: f32,
        _y_px: f32,
        _buttons: NativeMouseButtons,
    ) -> bool {
        false
    }

    fn queue_command_bar_pointer_button(
        _x_px: f32,
        _y_px: f32,
        _button: u8,
        _released: bool,
    ) -> bool {
        false
    }
}

pub(crate) struct FallbackBrowserPlugin;

impl Plugin for FallbackBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MissingRendererReported>()
            .add_systems(Update, report_missing_renderer);
    }
}

#[derive(Resource, Default)]
struct MissingRendererReported(bool);

fn report_missing_renderer(mut reported: ResMut<MissingRendererReported>) {
    if !reported.0 {
        reported.0 = true;
        warn!("browser_platform: no renderer on this platform, hosted pages will be missing");
    }
}
