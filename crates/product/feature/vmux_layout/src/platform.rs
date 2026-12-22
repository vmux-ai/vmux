#[cfg(feature = "host")]
use std::fs::{File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io;

#[cfg(feature = "host")]
use bevy::prelude::{Color, Entity};

#[cfg(feature = "host")]
pub(crate) use crate::fingerprint;
#[cfg(not(any(target_os = "macos", unix)))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;

#[cfg(not(any(target_os = "macos", unix)))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, any(feature = "host", not(target_os = "macos"))))]
mod unix;

pub(crate) trait LayoutPlatform {
    #[cfg(feature = "host")]
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)>;

    #[cfg(feature = "host")]
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "host")]
    fn try_lock_exclusive(file: &File) -> io::Result<bool>;

    #[cfg(feature = "host")]
    fn file_descriptor_id(file: &File) -> Option<String>;

    #[cfg(feature = "host")]
    fn default_window_background() -> Color;

    #[cfg(feature = "host")]
    fn supports_window_buttons() -> bool;

    #[cfg(feature = "host")]
    fn set_window_buttons_visible(window: Entity, visible: bool) -> bool;

    #[cfg(all(ui, feature = "ui"))]
    fn uses_native_bookmark_context_menu() -> bool;
}
