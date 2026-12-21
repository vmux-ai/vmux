#[cfg(host)]
use std::fs::{File, Metadata, OpenOptions};
#[cfg(host)]
use std::io::{self, ErrorKind};

#[cfg(host)]
use bevy::prelude::{Color, Entity};

use super::LayoutPlatform;

pub(crate) struct Host;

impl LayoutPlatform for Host {
    #[cfg(host)]
    fn metadata_identity(_metadata: &Metadata) -> Option<(u64, u64)> {
        None
    }

    #[cfg(host)]
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    #[cfg(host)]
    fn try_lock_exclusive(_file: &File) -> io::Result<bool> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }

    #[cfg(host)]
    fn file_descriptor_id(_file: &File) -> Option<String> {
        None
    }

    #[cfg(host)]
    fn default_window_background() -> Color {
        Color::BLACK
    }

    #[cfg(host)]
    fn supports_window_buttons() -> bool {
        false
    }

    #[cfg(host)]
    fn set_window_buttons_visible(_window: Entity, _visible: bool) -> bool {
        false
    }

    #[cfg(ui)]
    fn uses_native_bookmark_context_menu() -> bool {
        false
    }
}
