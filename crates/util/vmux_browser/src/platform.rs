use bevy::prelude::*;

pub(crate) struct BrowserPlatformPlugin;

impl Plugin for BrowserPlatformPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(target_os = "macos")]
        app.add_plugins(crate::driver::macos::MacosBrowserPlugin);
        #[cfg(not(target_os = "macos"))]
        app.add_plugins(crate::platform_fallback::FallbackBrowserPlugin);
    }
}
