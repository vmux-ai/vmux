use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_contract::team::Profile;
use vmux_ecs::PageMetadata;
use vmux_session::{AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, RunState};

use crate::event::ChatViewport;
use crate::host::{ImportedConversation, PendingAgentChoice};

#[derive(QueryData)]
pub(super) struct SessionProjectRow {
    pub(super) entity: Entity,
    pub(super) agent_id: Ref<'static, AgentId>,
    pub(super) name: Ref<'static, Name>,
    pub(super) state: Ref<'static, RunState>,
    pub(super) turn_meta: Option<Ref<'static, AgentTurnMeta>>,
    pub(super) profile: Option<Ref<'static, Profile>>,
    pub(super) queue: Ref<'static, PromptQueue>,
    pub(super) imported: Option<Ref<'static, ImportedConversation>>,
    pub(super) title: Option<Ref<'static, AgentConversationTitle>>,
    pub(super) loading: Has<vmux_ecs::Loading>,
    pub(super) children: Option<Ref<'static, Children>>,
    pub(super) approval: Option<Ref<'static, crate::RunApproval>>,
    pub(super) error: Option<Ref<'static, crate::RunError>>,
    pub(super) preparation: Option<Ref<'static, crate::Preparation>>,
    pub(super) authentication: Option<Ref<'static, crate::Authentication>>,
    pub(super) setup: Has<vmux_session::SetupPending>,
    pub(super) viewport: Option<&'static ChatViewport>,
}

#[derive(EntityEvent)]
pub(super) struct ProjectChatView {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) session: Entity,
    pub(super) meta: Option<PageMetadata>,
    pub(super) choice: Option<PendingAgentChoice>,
    pub(super) initialized: bool,
    pub(super) ready_sync: bool,
    pub(super) context: [bool; 7],
    pub(super) now: Option<Instant>,
}
