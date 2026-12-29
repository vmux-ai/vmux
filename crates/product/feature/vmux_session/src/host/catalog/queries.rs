use std::path::PathBuf;

use bevy_ecs::prelude::*;
pub use vmux_contract::workspace::ScopeProjectionRequest;
use vmux_ecs::{EntityTarget, UiState};
use vmux_session::Session;

use crate::state::{SessionCatalogUiState, SessionDetailUiState, SessionScopeUiState};

pub use vmux_contract::session::surface::{SessionCatalogView, SessionManagerView};

#[derive(Component, Clone)]
pub(super) struct SessionManagerFallback {
    pub(super) session: Entity,
    pub(super) work_dir: Option<String>,
}

impl SessionManagerFallback {
    pub(super) fn capture(
        target: &EntityTarget<Session>,
        work_dir: Option<&vmux_feature::command::CommandBarWorkDirectory>,
    ) -> Self {
        Self {
            session: vmux_ecs::EntityTargetOps(*target).entity(),
            work_dir: work_dir.map(|work_dir| work_dir.0.clone()),
        }
    }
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
