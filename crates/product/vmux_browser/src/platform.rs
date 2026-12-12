use bevy::prelude::*;

pub(crate) struct BrowserPlatformPlugin;

impl Plugin for BrowserPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(bevy_cef::prelude::CustomSchemeProxy(std::sync::Arc::new(
            |url, responser| {
                crate::driver::macos::favicon::FaviconProxyRequest::handle_cef(
                    url,
                    responser.clone(),
                ) || crate::driver::macos::map_tile::MapTileRequest::handle_cef(url, responser)
            },
        )));
        #[cfg(target_os = "macos")]
        app.add_plugins(crate::driver::macos::MacosBrowserPlugin);
        #[cfg(not(target_os = "macos"))]
        app.add_plugins(crate::platform_fallback::FallbackBrowserPlugin);
    }
}
