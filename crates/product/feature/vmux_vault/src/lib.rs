#![allow(clippy::too_many_arguments, clippy::type_complexity)]
#![cfg_attr(not(feature = "host"), allow(dead_code))]

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::VaultPlugin;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use tool::VaultToolPlugin;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub(crate) struct Feature;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod agent;
#[cfg(not(target_os = "ios"))]
mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(not(target_os = "ios"))]
mod platform;
pub mod state;
#[cfg(not(target_os = "ios"))]
pub mod storage;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod tool;
#[cfg(all(
    feature = "ui",
    feature = "host",
    any(target_os = "ios", target_os = "macos")
))]
mod ui;
