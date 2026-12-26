use bevy_ecs::prelude::{Component, Message};
use vmux_api::bookmark::BookmarkEditState;

use vmux_ecs::PageMetadata;

#[vmux_ecs::system_set]
pub struct BookmarkRequestSet;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookmarkToggleActiveRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleForUrlRequest {
    pub metadata: PageMetadata,
}

#[vmux_api::agent(Eq, Message)]
pub struct PinUrlRequest {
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
