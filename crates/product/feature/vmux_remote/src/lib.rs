pub use domain::{RemoteDomainPlugin, RemoteDomainSet};
#[cfg(feature = "host")]
pub use host::RemotePlugin;

#[cfg(feature = "client")]
pub mod client;
mod domain;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "client")]
mod storage;

#[vmux_feature::manifest("../vmux.ron")]
pub struct Feature;
