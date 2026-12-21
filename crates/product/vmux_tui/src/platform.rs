use std::fs::OpenOptions;
use std::path::Path;

#[cfg(feature = "window")]
use bevy::prelude::Entity;

#[cfg(feature = "window")]
use crate::Rgb;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use posix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod posix;
#[cfg(unix)]
mod unix;

pub(crate) trait TuiPlatform {
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool;

    fn apply_pipe_open_flags(options: &mut OpenOptions);

    fn login_shell() -> Option<String>;

    #[cfg(feature = "window")]
    fn present_window(
        entity: Entity,
        width: usize,
        height: usize,
        scale: f64,
        bg: Rgb,
        pixels: &mut [u8],
    ) -> bool;
}
