#[cfg(feature = "runtime")]
use std::fs;
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::path::Path;

#[cfg(feature = "window")]
use bevy_ecs::prelude::Entity;

use super::{TuiHostOs, TuiPlatform};
#[cfg(feature = "window")]
use crate::Rgb;

pub(crate) struct Host;

impl TuiHostOs for Host {
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, _options: &mut OpenOptions) -> bool {
        fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
    }

    #[cfg(feature = "runtime")]
    fn apply_pipe_open_flags(_options: &mut OpenOptions) {}

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String> {
        None
    }

    #[cfg(feature = "framework")]
    fn tty_device_path() -> Option<String> {
        None
    }

    #[cfg(feature = "framework")]
    fn install_termination_signals() {}

    #[cfg(feature = "framework")]
    fn take_termination_signal() -> Option<i32> {
        None
    }
}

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
