#[cfg(feature = "window")]
use bevy_ecs::prelude::Entity;

use super::TuiPlatform;
#[cfg(feature = "window")]
use crate::Rgb;

pub(crate) struct Host;

impl TuiPlatform for Host {
    #[cfg(feature = "window")]
    fn present_window(
        _entity: Entity,
        _width: usize,
        _height: usize,
        _scale: f64,
        _bg: Rgb,
        _pixels: &mut [u8],
    ) -> bool {
        true
    }
}
