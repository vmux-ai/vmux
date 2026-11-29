#[cfg(all(host, feature = "host"))]
pub use manifest::ExtensionManifest;

pub(crate) mod fs;
#[cfg(all(host, feature = "host"))]
mod manifest;
