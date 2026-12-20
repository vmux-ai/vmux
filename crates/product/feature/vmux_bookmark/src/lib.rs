#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
pub use host::{
    AddRequest, BookmarkContextMenuActive, BookmarkMenuKind, BookmarkMenuTarget, BookmarkPlugin,
    BookmarkRequestSet, BookmarkTextInputActive, BookmarkToolPlugin, CreateFolderRequest,
    MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest, RemoveFolderRequest,
    RemoveRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest, ShowBookmarkMenuRequest,
    ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
pub use store::{BookmarkDefaults, BookmarkStorePlugin};
pub use vmux_api::bookmark::SmartBookmarkFolder;
pub use vmux_ecs::{Bookmark, BookmarkOrder, Collapsed, Folder, PageMetadata, Pin, Uuid};

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
mod store;
