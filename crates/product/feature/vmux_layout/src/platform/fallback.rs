#[cfg(feature = "host")]
use bevy_ecs::prelude::Entity;

use super::LayoutPlatform;

pub(crate) struct Host;

impl LayoutPlatform for Host {
    #[cfg(feature = "host")]
    fn default_window_background() -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    #[cfg(feature = "host")]
    fn supports_window_buttons() -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn set_window_buttons_visible(_window: Entity, _visible: bool) -> bool {
        false
    }

    #[cfg(all(ui, feature = "ui"))]
    fn uses_native_bookmark_context_menu() -> bool {
        false
    }
}
