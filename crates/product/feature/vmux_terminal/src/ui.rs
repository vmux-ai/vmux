#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub use surface::*;

#[cfg(all(
    feature = "ui",
    feature = "host",
    any(target_os = "ios", target_os = "macos")
))]
pub(crate) mod monitor;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
mod state;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
mod surface;
