pub use domain::{RemoteDomainPlugin, RemoteDomainSet};
#[cfg(feature = "host")]
pub use host::RemotePlugin;

#[cfg(feature = "client")]
pub mod client;
mod domain;
#[cfg(feature = "client")]
mod driver;
#[cfg(feature = "host")]
mod host;

#[vmux_feature::manifest("../feature.ron")]
pub struct Feature;
