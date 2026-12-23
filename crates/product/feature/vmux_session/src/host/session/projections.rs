use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{EntityTarget, PageMetadata, UiState};
use vmux_session::{Route, Session, SessionId};

use super::super::composer::{ComposerSelectors, ComposerState};
use super::super::key::{ChatListSelection, ChatSelectorProjection};
use crate::event::{
    ChatAttachment, ChatBranchesState, ChatItem, ChatMediaState, ChatResumeState, ChatSnapshot,
    ChatTranscriptState, ComposerContext,
};
use crate::state::ChatUiState;

type ChatUiStateUpdates = UiState<ChatUiState>;

#[derive(SystemParam)]
pub struct SessionViews<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    targets: Query<'w, 's, &'static EntityTarget<Session>>,
    pages: Query<'w, 's, &'static PageMetadata, With<SessionView>>,
    sessions: Query<'w, 's, (Entity, &'static SessionId), With<Session>>,
}

impl SessionViews<'_, '_> {
    pub fn session(&self, webview: Entity) -> Option<Entity> {
        if let Ok(page) = self.pages.get(webview)
            && matches!(Route::parse(&page.url), Some(Route::Provider { .. }))
        {
            return None;
        }
        if let Ok(page) = self.pages.get(webview)
            && let Some(Route::Session(id)) = Route::parse(&page.url)
        {
            return self
                .sessions
                .iter()
                .find(|(_, candidate)| **candidate == id)
                .map(|(entity, _)| entity);
        }
        let stack = self.child_of.get(webview).ok()?.parent();
        self.targets
            .get(stack)
            .ok()
            .map(|target| vmux_ecs::EntityTargetOps(*target).entity())
    }
}

#[derive(Component)]
#[require(
    ChatUiStateUpdates,
    ChatAttachmentProjection,
    ChatSnapshotProjection,
    ChatTranscriptProjection,
    ChatMediaProjection,
    ChatBranchesProjection,
    ChatResumeProjection,
    ChatComposerContext,
    ComposerState,
    ComposerSelectors,
    super::super::prompt::ChatPromptFocusRevision,
    super::super::key::ActiveComposerMenu,
    ChatListSelection,
    ChatSelectorProjection,
    crate::onboarding::KeyPending
)]
pub struct SessionView;

#[derive(Component, Default)]
pub struct ChatComposerContext(pub ComposerContext);

#[derive(Component, Default)]
pub struct ChatSnapshotProjection(pub ChatSnapshot);

#[derive(Component, Default)]
pub struct ChatAttachmentProjection {
    pub selected: Vec<ChatAttachment>,
    pub previews: std::collections::HashMap<String, ChatAttachment>,
    pub pending: std::collections::HashSet<String>,
    pub resolved: std::collections::HashSet<String>,
    pub(crate) videos: std::collections::HashMap<String, crate::host::media::video::Source>,
}

#[derive(Component, Default)]
pub struct ChatMediaProjection(pub ChatMediaState);

#[derive(Component, Default)]
pub struct ChatTranscriptProjection {
    pub state: ChatTranscriptState,
    pub tail: Vec<ChatItem>,
    pub tail_start: u32,
}

pub struct TranscriptTail {
    pub items: Vec<ChatItem>,
    pub start: u32,
    pub total: u32,
}

pub struct TranscriptPage {
    pub items: Vec<ChatItem>,
    pub start: u32,
    pub end: u32,
    pub total: u32,
}

#[derive(Component)]
pub struct ChatHistoryQuery {
    pub webview: Entity,
    pub session: Entity,
    pub generation: u64,
    pub request_id: u64,
    pub before: u32,
    pub limit: u32,
}

#[derive(Component)]
pub struct ChatHistoryResult {
    pub webview: Entity,
    pub generation: u64,
    pub request_id: u64,
    pub page: Option<TranscriptPage>,
}

#[derive(Component, Default)]
pub struct ChatResumeProjection(pub ChatResumeState);

#[derive(Component, Default)]
pub struct ChatBranchesProjection(pub ChatBranchesState);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct ChatSynced;
