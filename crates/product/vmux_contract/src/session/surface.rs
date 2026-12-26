use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AgentAttachment;
use vmux_api::session::{Message, SessionId, SessionRoute};

#[cfg(feature = "ui")]
use vmux_ecs::UiState;
use vmux_ecs::{EntityTarget, EntityTargetOps, Order, PageMetadata, PageOpenTarget};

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
                SessionRoute::parse(&page.url),
                Some(SessionRoute::Provider { .. })
            )
        {
            return None;
        }
        if let Ok(page) = self.pages.get(webview)
            && let Some(SessionRoute::Session(id)) = SessionRoute::parse(&page.url)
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
            .map(|target| EntityTargetOps(*target).entity())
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

impl StartRequest {
    pub fn for_setup(cwd: PathBuf, agent: AgentId, target: PageOpenTarget) -> Self {
        let mut request = Self::from_prompt(String::new(), cwd, agent, target, Vec::new());
        request.setup = true;
        request
    }

    pub fn from_prompt(
        prompt: impl Into<String>,
        cwd: PathBuf,
        agent: AgentId,
        target: PageOpenTarget,
        attachments: Vec<AgentAttachment>,
    ) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_default();
        Self {
            create: CreateRequest::new(name, String::new(), cwd, Some(agent)),
            target,
            prompt,
            attachments,
            background: false,
            setup: false,
        }
    }

    pub fn from_prompt_background(prompt: impl Into<String>, cwd: PathBuf, agent: AgentId) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_default();
        Self {
            create: CreateRequest::new(name, String::new(), cwd, Some(agent)),
            target: PageOpenTarget::NewStack,
            prompt,
            attachments: Vec::new(),
            background: true,
            setup: false,
        }
    }

    pub fn from_prompt_with_id(
        id: SessionId,
        prompt: impl Into<String>,
        cwd: PathBuf,
        agent: AgentId,
        target: PageOpenTarget,
        attachments: Vec<AgentAttachment>,
    ) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_default();
        let operation_id = format!("session.create:{}", id.0);
        Self {
            create: CreateRequest::with_id(id, name, String::new(), cwd, Some(agent))
                .with_operation_id(operation_id),
            target,
            prompt,
            attachments,
            background: false,
            setup: false,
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
