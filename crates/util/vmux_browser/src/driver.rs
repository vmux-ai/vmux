use bevy::prelude::*;

pub(crate) mod appearance;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod native_focus;
#[cfg(not(target_os = "macos"))]
mod other;

pub struct BrowserPlatformPlugin;

impl Plugin for BrowserPlatformPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(target_os = "macos")]
        app.add_plugins(macos::MacosBrowserPlugin);
        #[cfg(not(target_os = "macos"))]
        app.add_plugins(other::FallbackBrowserPlugin);
    }
}
