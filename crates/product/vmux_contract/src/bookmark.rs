use bevy_ecs::prelude::{Component, Message};
use vmux_api::bookmark::BookmarkEditState;
pub use vmux_api::bookmark::{
    BookmarkPinUrlRequest as PinUrlRequest, BookmarkToggleRequest as BookmarkToggleActiveRequest,
};

use vmux_ecs::PageMetadata;

#[vmux_ecs::system_set]
pub struct BookmarkRequestSet;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleForUrlRequest {
    pub metadata: PageMetadata,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct BookmarkTextInputActive;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct BookmarkContextMenuActive;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct BookmarkEditProjection(pub BookmarkEditState);
