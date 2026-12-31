use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AgentAttachment;
use vmux_api::session::{Message, SessionId, SessionRoute};

#[cfg(feature = "ui")]
use vmux_ecs::UiState;
use vmux_ecs::{EntityTarget, Order, PageMetadata, PageOpenTarget};

use super::AgentConversationTitle;
use super::conversation::MessageContent;
use super::event::{ChatBranchesState, ComposerContext};
use super::model::{AgentId, CreateRequest, Session};
use super::onboarding::{AgentOption, KeyPending};
#[cfg(feature = "ui")]
use super::state::{ChatUiState, SessionCatalogUiState};

pub const USER_CHOICE_REQUESTED: &str = "User choice requested. Stop this turn and wait. vmux will resume this same conversation with the selected option.";

#[derive(Component)]
#[cfg_attr(feature = "ui", require(UiState<ChatUiState>))]
#[require(ChatBranchesProjection, ChatComposerContext, KeyPending)]
pub struct SessionView;

#[derive(Component)]
#[cfg_attr(feature = "ui", require(UiState<SessionCatalogUiState>))]
#[require(SessionCatalogView, KeyPending)]
pub struct SessionManagerView;

#[derive(Component, Default)]
pub struct SessionCatalogView;

#[derive(Component)]
#[require(KeyPending)]
pub struct SetupView;

#[derive(Component)]
pub struct SetupTarget;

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
            && matches!(
                SessionRoute::try_from(page.url.as_str()).ok(),
                Some(SessionRoute::Provider { .. })
            )
        {
            return None;
        }
        if let Ok(page) = self.pages.get(webview)
            && let Ok(SessionRoute::Session(id)) = SessionRoute::try_from(page.url.as_str())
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
            .map(|target| Entity::from(*target))
    }
}

#[derive(Component, Default)]
pub struct ChatComposerContext(pub ComposerContext);

#[derive(Component, Default)]
pub struct ChatBranchesProjection(pub ChatBranchesState);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct ChatSynced;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PendingAgentChoice {
    pub session_entity: Entity,
    pub question: String,
    pub options: Vec<String>,
}

#[derive(Message, Clone)]
pub struct ProvidersChanged(pub Vec<AgentOption>);

#[derive(Message)]
pub struct RecoverPrompt {
    pub session: SessionId,
    pub text: String,
}

#[derive(Message, Clone, Debug)]
pub struct StartRequest {
    pub create: CreateRequest,
    pub target: PageOpenTarget,
    pub prompt: String,
    pub attachments: Vec<AgentAttachment>,
    pub background: bool,
    pub setup: bool,
}

impl Default for StartRequest {
    fn default() -> Self {
        Self {
            create: CreateRequest::default(),
            target: PageOpenTarget::NewStack,
            prompt: String::new(),
            attachments: Vec::new(),
            background: false,
            setup: false,
        }
    }
}

impl
    From<(
        String,
        PathBuf,
        AgentId,
        PageOpenTarget,
        Vec<AgentAttachment>,
    )> for StartRequest
{
    fn from(
        (prompt, cwd, agent, target, attachments): (
            String,
            PathBuf,
            AgentId,
            PageOpenTarget,
            Vec<AgentAttachment>,
        ),
    ) -> Self {
        let name = AgentConversationTitle::try_from(prompt.as_str())
            .map(|title| title.0)
            .unwrap_or_default();
        Self {
            create: CreateRequest {
                name,
                cwd,
                agent: Some(agent),
                ..Default::default()
            },
            target,
            prompt,
            attachments,
            ..Default::default()
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ImportedConversation {
    pub source_agent: String,
    pub source_sid: String,
    pub truncated: bool,
    pub first_prompt: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandoffEvent;

pub struct HandoffEventBatch(pub Vec<(HandoffEvent, Order, MessageContent, ChildOf)>);

impl From<(Entity, Vec<Message>)> for HandoffEventBatch {
    fn from((session, messages): (Entity, Vec<Message>)) -> Self {
        let mut events = Vec::with_capacity(messages.len());
        for (index, message) in messages.into_iter().enumerate() {
            let order = u32::try_from(index).unwrap_or(u32::MAX);
            events.push((
                HandoffEvent,
                Order(order),
                MessageContent(message),
                ChildOf(session),
            ));
        }
        Self(events)
    }
}

pub struct SessionHandoffMessages(pub Vec<Message>);

impl<'a, I> From<(Entity, I)> for SessionHandoffMessages
where
    I: IntoIterator<Item = (&'a ChildOf, &'a Order, &'a MessageContent)>,
{
    fn from((session, events): (Entity, I)) -> Self {
        let mut ordered = Vec::new();
        for (parent, order, content) in events {
            if parent.parent() == session {
                ordered.push((order.0, &content.0));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut messages = Vec::with_capacity(ordered.len());
        for (_, message) in ordered {
            messages.push(message.clone());
        }
        Self(messages)
    }
}
