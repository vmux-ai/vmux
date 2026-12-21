use std::fs::OpenOptions;
use std::path::Path;

#[cfg(feature = "window")]
use bevy::prelude::Entity;

use super::TuiPlatform;
use super::unix::UnixPlatform;
#[cfg(feature = "window")]
use crate::Rgb;

pub(crate) struct Host;

impl TuiPlatform for Host {
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool {
        UnixPlatform::prepare_preview_open(path, options)
    }

    fn apply_pipe_open_flags(options: &mut OpenOptions) {
        UnixPlatform::apply_pipe_open_flags(options);
    }

    fn login_shell() -> Option<String> {
        UnixPlatform::login_shell()
    }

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
