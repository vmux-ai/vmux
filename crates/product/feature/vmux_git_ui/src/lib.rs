#[cfg(feature = "host")]
pub use host::GitUiPlugin;

#[cfg(feature = "host")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
mod host;

#[cfg(feature = "ui")]
pub mod ui;
