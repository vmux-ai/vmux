#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
pub use host::{BookmarkPlugin, BookmarkToolPlugin};
pub use store::BookmarkStorePlugin;
pub use vmux_api::bookmark::SmartBookmarkFolder;
pub use vmux_ecs::{Bookmark, BookmarkOrder, Collapsed, Folder, PageMetadata, Pin, Uuid};

#[cfg(feature = "host")]
#[vmux_feature::manifest("feature.ron", gen(cli))]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
mod store;
