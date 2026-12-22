use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{EntityTarget, PageMetadata, UiState};
use vmux_session::{Route, Session, SessionId};

use super::super::composer::{ComposerSelectors, ComposerState};
use super::super::key::{ChatListSelection, ChatSelectorProjection};
use super::super::projection::ChatTurnProjection;
use crate::event::{
    CHAT_HISTORY_MAX_PAGE_SIZE, CHAT_HISTORY_PAGE_SIZE, ChatAttachment, ChatBranch,
    ChatBranchesState, ChatItem, ChatMediaState, ChatResumeState, ChatSnapshot,
    ChatTranscriptState, ComposerContext, ResumableSessions,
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

pub trait ChatTranscriptHistory {
    fn prompt_history(&self, snapshot: &ChatSnapshotProjection) -> Vec<String>;

    fn start_history_query(&mut self, webview: Entity, session: Entity)
    -> Option<ChatHistoryQuery>;

    fn finish_history_query(&mut self, result: &ChatHistoryResult) -> bool;

    fn refresh_activity(&mut self);
}

impl ChatTranscriptHistory for ChatTranscriptProjection {
    fn prompt_history(&self, snapshot: &ChatSnapshotProjection) -> Vec<String> {
        let mut history = Vec::new();
        for item in &self.state.items {
            let ChatItem::User { text, .. } = item else {
                continue;
            };
            if !text.trim().is_empty() {
                history.push(text.clone());
            }
        }
        for prompt in &snapshot.0.queued {
            if !prompt.text.trim().is_empty() {
                history.push(prompt.text.clone());
            }
        }
        history
    }

    fn start_history_query(
        &mut self,
        webview: Entity,
        session: Entity,
    ) -> Option<ChatHistoryQuery> {
        if self.state.loaded_start == 0 || self.state.loading {
            return None;
        }
        self.state.request_id = self.state.request_id.wrapping_add(1).max(1);
        self.state.loading = true;
        Some(ChatHistoryQuery {
            webview,
            session,
            generation: self.state.generation,
            request_id: self.state.request_id,
            before: self.state.loaded_start,
            limit: CHAT_HISTORY_PAGE_SIZE.min(CHAT_HISTORY_MAX_PAGE_SIZE),
        })
    }

    fn finish_history_query(&mut self, result: &ChatHistoryResult) -> bool {
        if result.generation != self.state.generation
            || result.request_id != self.state.request_id
            || !self.state.loading
        {
            return false;
        }
        self.state.loading = false;
        let Some(page) = result.page.as_ref() else {
            return true;
        };
        if page.end != self.state.loaded_start || page.start > page.end || page.end > page.total {
            return true;
        }
        self.state.items.splice(0..0, page.items.iter().cloned());
        self.state.loaded_start = page.start;
        self.state.total = self.state.total.max(page.total);
        self.state.prepend_revision = self.state.prepend_revision.wrapping_add(1).max(1);
        self.refresh_activity();
        true
    }

    fn refresh_activity(&mut self) {
        let (subagents, tasks) = ChatTurnProjection::activity_counts(&self.state.items);
        self.state.active_subagents = subagents;
        self.state.active_tasks = tasks;
    }
}

#[derive(Component, Default)]
pub struct ChatResumeProjection(pub ChatResumeState);

pub trait ChatResumeQuerying {
    fn start(&mut self, active: bool, query: String) -> Option<u64>;

    fn finish(&mut self, sessions: &ResumableSessions) -> bool;
}

impl ChatResumeQuerying for ChatResumeProjection {
    fn start(&mut self, active: bool, query: String) -> Option<u64> {
        if self.0.active == active && self.0.query == query {
            return None;
        }
        self.0.request_id = self.0.request_id.wrapping_add(1).max(1);
        self.0.active = active;
        self.0.query = query;
        self.0.sessions.clear();
        self.0.rows.clear();
        self.0.total = 0;
        self.0.loading = active;
        Some(self.0.request_id)
    }

    fn finish(&mut self, sessions: &ResumableSessions) -> bool {
        if self.0.request_id != sessions.request_id
            || self.0.query != sessions.query
            || !self.0.active
        {
            return false;
        }
        self.0.sessions.clone_from(&sessions.sessions);
        self.0.rows = super::super::command_bar::ResumeRows::project(&sessions.sessions);
        self.0.total = sessions.total;
        self.0.loading = false;
        true
    }
}

#[derive(Component, Default)]
pub struct ChatBranchesProjection(pub ChatBranchesState);

pub struct ChatBranchesProjectionMut<'a>(pub &'a mut ChatBranchesProjection);

impl ChatBranchesProjectionMut<'_> {
    pub fn start(&mut self, project: String) -> u64 {
        self.0.0.request_id = self.0.0.request_id.wrapping_add(1).max(1);
        self.0.0.project = project;
        self.0.0.branches.clear();
        self.0.0.loading = true;
        self.0.0.request_id
    }

    pub fn finish(&mut self, request_id: u64, project: &str, branches: Vec<ChatBranch>) -> bool {
        if self.0.0.request_id != request_id || self.0.0.project != project {
            return false;
        }
        self.0.0.branches = branches;
        self.0.0.loading = false;
        true
    }
}

#[derive(Component)]
pub struct ChatSynced;
