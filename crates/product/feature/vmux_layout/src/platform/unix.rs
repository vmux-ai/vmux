#[cfg(feature = "host")]
use std::fs::{File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io::{self, ErrorKind};
#[cfg(feature = "host")]
use std::os::fd::AsRawFd;
#[cfg(feature = "host")]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

#[cfg(feature = "host")]
use bevy::prelude::{Color, Entity};

use super::LayoutPlatform;

pub(crate) struct Host;

impl LayoutPlatform for Host {
    #[cfg(feature = "host")]
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)> {
        Some((metadata.dev(), metadata.ino()))
    }

    #[cfg(feature = "host")]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "host")]
    fn try_lock_exclusive(file: &File) -> io::Result<bool> {
        loop {
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(error);
        }
    }

    #[cfg(feature = "host")]
    fn file_descriptor_id(file: &File) -> Option<String> {
        Some(file.as_raw_fd().to_string())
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
