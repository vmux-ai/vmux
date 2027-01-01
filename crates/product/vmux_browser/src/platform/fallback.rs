use std::process::Command;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_cef::prelude::{Browsers, CefPlugin, has_browser, is_windowed};

use super::{ConfiguredCefPlugin, ExternalOpenCommand, WindowedViewWindowMatch};

pub(crate) const SUPPORTS_AUTH_MODAL: bool = false;

impl From<&mut CefPlugin> for ConfiguredCefPlugin {
    fn from(_plugin: &mut CefPlugin) -> Self {
        Self(())
    }
}

impl From<(&Browsers, Entity, Entity)> for WindowedViewWindowMatch {
    fn from((browsers, owner, _host): (&Browsers, Entity, Entity)) -> Self {
        Self(has_browser(&browsers, owner) && is_windowed(&browsers, &owner) == Some(true))
    }
}

impl From<&str> for ExternalOpenCommand {
    fn from(url: &str) -> Self {
        if cfg!(target_os = "windows") {
            let mut cmd = Command::new("rundll32.exe");
            cmd.args(["url.dll,FileProtocolHandler", url]);
            Self(cmd)
        } else {
            let mut cmd = Command::new("xdg-open");
            cmd.arg(url);
            Self(cmd)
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
