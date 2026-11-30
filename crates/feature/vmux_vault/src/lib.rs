#![allow(clippy::too_many_arguments, clippy::type_complexity)]
#![cfg_attr(not(feature = "host"), allow(dead_code))]

#[cfg(all(host, feature = "host"))]
pub use host::VaultPlugin;
#[cfg(all(host, feature = "host"))]
pub use tool::VaultToolPlugin;

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(all(host, feature = "host"))]
mod agent;
#[cfg(all(host, feature = "host"))]
mod driver;
#[cfg(all(host, feature = "host"))]
mod host;
pub mod state;
#[cfg(host)]
pub mod storage;
#[cfg(all(host, feature = "host"))]
mod tool;
#[cfg(all(ui, feature = "host"))]
mod ui;
