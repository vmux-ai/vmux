#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
pub use host::VaultPlugin;
#[cfg(feature = "host")]
pub use platform::VaultEnvConfig;
#[cfg(feature = "host")]
pub use tool::VaultToolPlugin;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub(crate) struct Feature;

#[cfg(feature = "host")]
mod agent;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
pub mod state;
#[cfg(feature = "host")]
pub mod storage;
#[cfg(feature = "host")]
mod tool;
#[cfg(feature = "ui")]
pub mod ui;
