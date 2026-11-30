use bevy::prelude::*;
use vmux_api::bookmark::{
    BookmarkMenuEntryRequest, BookmarkMenuFolderRequest, BookmarkMenuPinRequest,
    BookmarkMenuRootRequest,
};
use vmux_command::CommandInvocation;
use vmux_ecs::PageMetadata;

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BookmarkToggleActiveRequest;

impl TryFrom<&CommandInvocation> for BookmarkToggleActiveRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "bookmark_toggle_active")
            .then_some(Self)
            .ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BookmarkPinActiveRequest;

impl TryFrom<&CommandInvocation> for BookmarkPinActiveRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "bookmark_pin_active")
            .then_some(Self)
            .ok_or(())
    }
}

#[vmux_command::command(message)]
#[vmux_api::agent(Eq, Message)]
pub struct CreateFolderRequest {
    pub name: String,
    pub parent: Option<String>,
}

impl CreateFolderRequest {
    pub fn root(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            parent: None,
        }
    }

    pub fn child(name: impl Into<String>, parent: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            parent: Some(parent.into()),
        }
    }
}

impl TryFrom<&CommandInvocation> for CreateFolderRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "bookmark_new_folder")
            .then(|| Self::root("New Folder"))
            .ok_or(())
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleForUrlRequest {
    pub metadata: PageMetadata,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RenameRequest {
    pub uuid: String,
    pub name: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MoveRequest {
    pub uuid: String,
    pub folder: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MovePinRequest {
    pub uuid: String,
    pub folder: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ReorderPinRequest {
    pub uuid: String,
    pub target_uuid: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct MoveFolderRequest {
    pub uuid: String,
    pub parent: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RemoveFolderRequest {
    pub uuid: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RenameFolderRequest {
    pub uuid: String,
    pub name: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToggleFolderRequest {
    pub uuid: String,
}

#[vmux_api::agent(Eq, Message)]
pub struct PinRequest {
    pub uuid: String,
}

#[vmux_api::agent(Eq, Message)]
pub struct PinUrlRequest {
    pub metadata: PageMetadata,
}

#[vmux_api::agent(Eq, Message)]
pub struct UnpinRequest {
    pub uuid: String,
}

#[derive(Message, Clone, Debug)]
pub struct ShowBookmarkMenuRequest {
    pub webview: Entity,
    pub target: BookmarkMenuTarget,
}

impl ShowBookmarkMenuRequest {
    pub fn kind(&self) -> BookmarkMenuKind {
        self.target.kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkMenuKind {
    Root,
    Pin,
    Entry,
    Folder,
}

#[derive(Clone, Debug)]
pub struct BookmarkMenuTarget {
    pub kind: BookmarkMenuKind,
    pub uuid: Option<String>,
    pub active_page: Option<PageMetadata>,
}

impl From<BookmarkMenuRootRequest> for BookmarkMenuTarget {
    fn from(_: BookmarkMenuRootRequest) -> Self {
        Self {
            kind: BookmarkMenuKind::Root,
            uuid: None,
            active_page: None,
        }
    }
}

impl From<BookmarkMenuPinRequest> for BookmarkMenuTarget {
    fn from(request: BookmarkMenuPinRequest) -> Self {
        Self {
            kind: BookmarkMenuKind::Pin,
            uuid: Some(request.uuid),
            active_page: None,
        }
    }
}

impl From<BookmarkMenuEntryRequest> for BookmarkMenuTarget {
    fn from(request: BookmarkMenuEntryRequest) -> Self {
        Self {
            kind: BookmarkMenuKind::Entry,
            uuid: Some(request.uuid),
            active_page: None,
        }
    }
}

impl From<BookmarkMenuFolderRequest> for BookmarkMenuTarget {
    fn from(request: BookmarkMenuFolderRequest) -> Self {
        Self {
            kind: BookmarkMenuKind::Folder,
            uuid: Some(request.uuid),
            active_page: request.active_page,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BookmarkTextInputActive;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BookmarkContextMenuActive;
