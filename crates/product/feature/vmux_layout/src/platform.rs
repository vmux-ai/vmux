#[cfg(feature = "host")]
use bevy_ecs::prelude::Entity;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;

pub(crate) trait LayoutPlatform {
    #[cfg(feature = "host")]
    fn default_window_background() -> [f32; 4];

    #[cfg(feature = "host")]
    fn supports_window_buttons() -> bool;

    #[cfg(feature = "host")]
    fn set_window_buttons_visible(window: Entity, visible: bool) -> bool;

    #[cfg(all(ui, feature = "ui"))]
    fn uses_native_bookmark_context_menu() -> bool;
}
