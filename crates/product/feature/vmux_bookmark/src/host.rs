use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
pub use vmux_api::bookmark::{
    BookmarkAddRequest as AddRequest, BookmarkRemoveRequest as RemoveRequest,
};
use vmux_contract::agent::AgentRequestMessagePlugin;
pub use vmux_contract::bookmark::BookmarkRequestSet;

pub use request::{
    BookmarkContextMenuActive, BookmarkMenuKind, BookmarkMenuTarget, BookmarkTextInputActive,
    CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest,
    RemoveFolderRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest,
    ShowBookmarkMenuRequest, ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use runtime::{BookmarkEntities, BookmarkRuntimePlugin};
pub use tool::BookmarkToolPlugin;
pub use undo::{DeletedBookmark, DeletedFolder};

mod cli;
mod editor;
mod entry;
mod folder;
mod input;
mod menu;
mod request;
mod runtime;
#[cfg(test)]
mod tests;
mod tool;
mod undo;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct EntryPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FolderPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PinPhase;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SyncPhase;

pub struct BookmarkPlugin;

impl Plugin for BookmarkPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AgentRequestMessagePlugin::<AddRequest>::default(),
            AgentRequestMessagePlugin::<CreateFolderRequest>::default(),
            AgentRequestMessagePlugin::<PinRequest>::default(),
            AgentRequestMessagePlugin::<PinUrlRequest>::default(),
            AgentRequestMessagePlugin::<RemoveRequest>::default(),
            AgentRequestMessagePlugin::<UnpinRequest>::default(),
        ))
        .add_plugins((
            BookmarkRuntimePlugin,
            crate::store::BookmarkStorePlugin,
            BookmarkToolPlugin,
            menu::BookmarkMenuPlugin,
        ));
    }
}
