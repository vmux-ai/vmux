#[cfg(all(host, feature = "app"))]
pub(crate) mod media;
#[cfg(feature = "preferences")]
pub(crate) mod preferences;
#[cfg(all(host, feature = "thumbnail"))]
pub(crate) mod thumbnail;
#[cfg(all(host, feature = "app"))]
pub(crate) mod video;
