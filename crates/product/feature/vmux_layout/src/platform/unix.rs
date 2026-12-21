use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

use bevy::prelude::{Color, Entity};

use super::LayoutPlatform;

pub(crate) struct Host;

impl LayoutPlatform for Host {
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)> {
        Some((metadata.dev(), metadata.ino()))
    }

    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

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

    fn file_descriptor_id(file: &File) -> Option<String> {
        Some(file.as_raw_fd().to_string())
    }

    fn default_window_background() -> Color {
        Color::BLACK
    }

    fn supports_window_buttons() -> bool {
        false
    }

    fn set_window_buttons_visible(_window: Entity, _visible: bool) -> bool {
        false
    }

    #[cfg(ui)]
    fn uses_native_bookmark_context_menu() -> bool {
        false
    }
}
