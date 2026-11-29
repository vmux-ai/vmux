#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
pub use host::{BookmarkPlugin, BookmarkToolPlugin};
pub use store::BookmarkStorePlugin;
pub use vmux_api::bookmark::SmartBookmarkFolder;
pub use vmux_ecs::{Bookmark, BookmarkOrder, Collapsed, Folder, PageMetadata, Pin, Uuid};

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(feature = "host")]
mod host;
mod store;
mod store_io;
