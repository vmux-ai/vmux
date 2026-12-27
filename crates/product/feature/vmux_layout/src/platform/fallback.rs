#[cfg(feature = "host")]
use bevy_app::{App, Plugin};

#[cfg(feature = "host")]
pub(crate) const DEFAULT_WINDOW_BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

#[cfg(feature = "host")]
pub(crate) const SUPPORTS_WINDOW_BUTTONS: bool = false;

#[cfg(all(ui, feature = "ui"))]
pub(crate) const USES_NATIVE_BOOKMARK_CONTEXT_MENU: bool = false;

#[cfg(feature = "host")]
pub(crate) struct PlatformWindowButtonsPlugin;

#[cfg(feature = "host")]
impl Plugin for PlatformWindowButtonsPlugin {
    fn build(&self, _app: &mut App) {}
}
