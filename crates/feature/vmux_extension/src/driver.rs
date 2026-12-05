#[cfg(all(host, feature = "host"))]
pub use manifest::ExtensionManifest;

#[cfg(all(host, feature = "host"))]
pub(crate) mod bridge;
pub(crate) mod fs;
#[cfg(all(host, feature = "host"))]
mod manifest;
