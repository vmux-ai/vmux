#[cfg(feature = "host")]
pub use host::{
    AddRequest, BookmarkContextMenuActive, BookmarkMenuKind, BookmarkMenuTarget, BookmarkPlugin,
    BookmarkRequestSet, BookmarkTextInputActive, BookmarkToolPlugin, CreateFolderRequest,
    DeletedBookmark, DeletedFolder, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest,
    PinUrlRequest, RemoveFolderRequest, RemoveRequest, RenameFolderRequest, RenameRequest,
    ReorderPinRequest, ShowBookmarkMenuRequest, ToggleFolderRequest, ToggleForUrlRequest,
    UnpinRequest,
};
pub use store::{BookmarkDefaults, BookmarkStorePlugin};
pub use vmux_api::bookmark::SmartBookmarkFolder;
pub use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
pub use vmux_ecs::{Collapsed, PageMetadata, Uuid};

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
mod store;
