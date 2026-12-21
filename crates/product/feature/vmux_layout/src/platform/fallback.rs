#[cfg(feature = "host")]
use std::fs::{File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io::{self, ErrorKind};

#[cfg(feature = "host")]
use bevy::prelude::{Color, Entity};

use super::LayoutPlatform;

pub(crate) struct Host;

impl LayoutPlatform for Host {
    #[cfg(feature = "host")]
    fn metadata_identity(_metadata: &Metadata) -> Option<(u64, u64)> {
        None
    }

    #[cfg(feature = "host")]
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    #[cfg(feature = "host")]
    fn try_lock_exclusive(_file: &File) -> io::Result<bool> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }

    #[cfg(feature = "host")]
    fn file_descriptor_id(_file: &File) -> Option<String> {
        None
    }

    #[cfg(feature = "host")]
    fn default_window_background() -> Color {
        Color::BLACK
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
