use bevy::prelude::*;
pub use vmux_api::bookmark::{
    BookmarkAddRequest as AddRequest, BookmarkRemoveRequest as RemoveRequest,
};
use vmux_ecs::agent::AgentRequestAppExt;
pub use vmux_ecs::bookmark::BookmarkRequestSet;

pub use request::{
    BookmarkContextMenuActive, BookmarkMenuKind, BookmarkMenuTarget, BookmarkTextInputActive,
    CreateFolderRequest, MoveFolderRequest, MovePinRequest, MoveRequest, PinRequest, PinUrlRequest,
    RemoveFolderRequest, RenameFolderRequest, RenameRequest, ReorderPinRequest,
    ShowBookmarkMenuRequest, ToggleFolderRequest, ToggleForUrlRequest, UnpinRequest,
};
use runtime::{BookmarkEntities, BookmarkRuntimePlugin};
pub use tool::BookmarkToolPlugin;

mod cli;
mod editor;
mod entry;
mod folder;
mod input;
#[cfg(target_os = "macos")]
mod menu;
mod request;
mod runtime;
#[cfg(test)]
mod tests;
mod tool;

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
        app.add_agent_message::<AddRequest>()
            .add_agent_message::<CreateFolderRequest>()
            .add_agent_message::<PinRequest>()
            .add_agent_message::<PinUrlRequest>()
            .add_agent_message::<RemoveRequest>()
            .add_agent_message::<UnpinRequest>()
            .add_plugins((
                BookmarkRuntimePlugin,
                crate::store::BookmarkStorePlugin,
                BookmarkToolPlugin,
            ));

        #[cfg(target_os = "macos")]
        app.add_plugins(menu::BookmarkMenuPlugin);
    }
}
