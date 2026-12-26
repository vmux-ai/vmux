use std::collections::HashMap;

use bevy_ecs::prelude::*;
use vmux_api::prompt_media::ChatAttachment;
use vmux_api::session::{
    ConversationEvent as SerializedConversationEvent, RemoteAgent, RemoteApproval, RemoteEvent,
    RemoteMediaEntry, RemoteModelState, RemoteSession, RemoteStatus,
};

use super::event::{ChatComposerEffect, ChatMediaState, ChatSnapshot, ModeState, ModelState};

#[derive(Component)]
pub struct ChatRuntime;

#[derive(Message)]
pub struct PublishComposerEffect(pub ChatComposerEffect);

#[derive(Message)]
pub struct RepublishChatUiState;

#[derive(Message)]
pub struct Reported(pub RemoteEvent);

#[derive(Message)]
pub struct Submitted;

#[derive(Component, PartialEq)]
pub struct Conversation {
    pub session: Option<RemoteSession>,
    pub status: RemoteStatus,
    pub approval: Option<RemoteApproval>,
}

impl Default for Conversation {
    fn default() -> Self {
        Self {
            session: None,
            status: RemoteStatus::Idle,
            approval: None,
        }
    }
}

#[derive(Component, Default, PartialEq)]
pub struct Log {
    pub through_seq: u64,
    pub events: Vec<SerializedConversationEvent>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = SessionConversationLogs)]
pub struct LogSession(pub Entity);

#[derive(Component)]
#[relationship_target(relationship = LogSession)]
pub struct SessionConversationLogs(Vec<Entity>);

#[derive(Component, Default, PartialEq)]
pub struct LiveTurn(pub String);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Agents(pub Vec<RemoteAgent>);

#[derive(Component, Default)]
pub struct Snapshot(pub ChatSnapshot);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Models(pub RemoteModelState);

#[derive(Component, Default)]
pub struct Picker(pub ModelState);

#[derive(EntityEvent)]
pub struct ChatModelStateChanged {
    #[event_target]
    pub webview: Entity,
    pub state: ModelState,
}

impl ChatModelStateChanged {
    pub fn new(webview: Entity, state: ModelState) -> Self {
        Self { webview, state }
    }
}

#[derive(EntityEvent)]
pub struct ChatModeStateChanged {
    #[event_target]
    pub webview: Entity,
    pub state: ModeState,
}

impl ChatModeStateChanged {
    pub fn new(webview: Entity, state: ModeState) -> Self {
        Self { webview, state }
    }
}

#[derive(Message)]
pub struct Attach(pub Vec<ChatAttachment>);

#[derive(Message)]
pub struct RemoveAttachment(pub String);

#[derive(Component, Default)]
pub struct ChatPromptFocusRevision(pub u64);

#[derive(Component, Default, PartialEq)]
pub struct Attachments(pub Vec<ChatAttachment>);

#[derive(Component, Default, PartialEq)]
pub struct AttachmentPreviews(pub HashMap<String, ChatAttachment>);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Browsed {
    pub request_id: u64,
    pub query: String,
    pub entries: Vec<RemoteMediaEntry>,
}

#[derive(Component, Default)]
pub struct Media(pub ChatMediaState);
