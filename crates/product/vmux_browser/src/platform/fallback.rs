use std::process::Command;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_cef::prelude::{Browsers, CefPlugin};

use crate::platform::BrowserPlatform;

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
}

pub(crate) struct FallbackBrowserPlugin;

impl Plugin for FallbackBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, report_missing_renderer);
        let world = app.world_mut();
        if world
            .query::<&MissingRendererReported>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Fallback renderer"),
                MissingRendererReported::default(),
            ));
        }
    }
}

#[derive(Component, Default)]
struct MissingRendererReported(bool);

fn report_missing_renderer(If(mut reported): If<Single<&mut MissingRendererReported>>) {
    if !reported.0 {
        reported.0 = true;
        warn!("browser_platform: no renderer on this platform, hosted pages will be missing");
    }
}
