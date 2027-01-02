use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_ecs::prelude::*;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct CloseRequiresConfirmation;

#[derive(Message, Clone, Debug)]
pub struct TerminalLayoutSpawnRequest {
    pub stack: Entity,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabLayoutSpawnContent {
    pub url: Option<String>,
    pub pending_prompt: Option<String>,
}

impl<U: Into<String>> From<(U, Option<String>)> for TabLayoutSpawnContent {
    fn from((url, pending_prompt): (U, Option<String>)) -> Self {
        Self {
            url: Some(url.into()),
            pending_prompt,
        }
    }
}

#[derive(Message, Clone, Debug)]
pub struct TabLayoutSpawnRequest {
    pub space: Entity,
    pub primary_window: Entity,
    pub name: Option<String>,
    pub startup_dir: Option<PathBuf>,
    pub content: TabLayoutSpawnContent,
    pub clear_pending_stack: bool,
    pub focus: bool,
    pub retire_tab: Option<Entity>,
}

#[derive(Message, Clone)]
pub struct BrowserNavigateRequest {
    pub url: String,
    pub pane: Option<String>,
    pub request_id: Option<[u8; 16]>,
    pub new_stack: bool,
    pub profile: Option<String>,
}

#[derive(Message, Clone)]
pub struct BrowserGoBackRequest {
    pub pane: Option<String>,
}

#[derive(Message, Clone)]
pub struct BrowserGoForwardRequest {
    pub pane: Option<String>,
}

#[derive(Message, Clone)]
pub struct OpenInNewStackRequest {
    pub url: String,
}

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreRequest;

#[derive(Message, Clone, Copy)]
pub struct LayoutRestoreCommitted;

#[derive(Component, Default)]
pub struct StateRevision(pub u64);

#[derive(Component, Default)]
pub struct LayoutGeometryRevision(pub u64);

#[derive(Component)]
pub struct ProjectionReceipt<T: Send + Sync + 'static> {
    pub revision: u64,
    pub body: String,
    payload: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> From<(u64, String)> for ProjectionReceipt<T> {
    fn from((revision, body): (u64, String)) -> Self {
        Self {
            revision,
            body,
            payload: PhantomData,
        }
    }
}
