use std::path::PathBuf;

use bevy_ecs::prelude::*;
pub use vmux_contract::workspace::ScopeProjectionRequest;
use vmux_ecs::UiState;

use crate::state::{SessionCatalogUiState, SessionDetailUiState, SessionScopeUiState};

pub use vmux_contract::session::surface::{SessionCatalogView, SessionManagerView};

#[derive(Component, Clone)]
pub(super) struct SessionManagerFallback {
    pub(super) session: Entity,
    pub(super) work_dir: Option<String>,
}

pub(super) type SessionCatalogUiStateComponent = UiState<SessionCatalogUiState>;
pub(super) type SessionDetailUiStateComponent = UiState<SessionDetailUiState>;
pub(super) type SessionScopeUiStateComponent = UiState<SessionScopeUiState>;

#[derive(Component, Default)]
#[require(SessionCatalogView, SessionDetailUiStateComponent)]
pub(super) struct SessionDetailView;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(SessionCatalogView, SessionScopeUiStateComponent)]
pub(crate) struct SessionScopeView(pub(crate) PathBuf);
