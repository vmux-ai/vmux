#[cfg(host)]
use std::fs::{File, Metadata, OpenOptions};
#[cfg(host)]
use std::io;

#[cfg(host)]
use bevy::prelude::{Color, Entity};

#[cfg(not(any(target_os = "macos", all(unix, host))))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, host, not(target_os = "macos")))]
pub(crate) use unix::Host;

#[cfg(not(any(target_os = "macos", all(unix, host))))]
mod fallback;
#[cfg(host)]
pub(crate) mod fingerprint;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, host))]
mod unix;

pub(crate) trait LayoutPlatform {
    #[cfg(host)]
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)>;

    #[cfg(host)]
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(host)]
    fn try_lock_exclusive(file: &File) -> io::Result<bool>;

    #[cfg(host)]
    fn file_descriptor_id(file: &File) -> Option<String>;

    #[cfg(host)]
    fn default_window_background() -> Color;

    #[cfg(host)]
    fn supports_window_buttons() -> bool;

    #[cfg(host)]
    fn set_window_buttons_visible(window: Entity, visible: bool) -> bool;

    #[cfg(ui)]
    fn uses_native_bookmark_context_menu() -> bool;
}
