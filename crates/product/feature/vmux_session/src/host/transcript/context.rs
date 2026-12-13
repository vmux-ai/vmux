use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_ecs::team::Profile;
use vmux_session::{AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, RunState};

use super::ChatProjection;
use super::push::PushWorld;
use crate::host::{ImportedConversation, PendingAgentChoice};

impl PushWorld<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn project_session(
        &self,
        session: Entity,
        agent_id: &AgentId,
        name: &Name,
        state: &RunState,
        turn_meta: Option<&AgentTurnMeta>,
        profile: Option<&Profile>,
        user_profile: Option<&Profile>,
        meta: Option<&PageMetadata>,
        queue: &PromptQueue,
        imported: Option<&ImportedConversation>,
        title: Option<&AgentConversationTitle>,
        transcript_loading: bool,
        choice: Option<&PendingAgentChoice>,
        initialized: bool,
    ) -> ChatProjection {
        let viewport = (!initialized)
            .then(|| self.viewports.get(session).ok())
            .flatten();
        let imported_messages = self.handoffs.messages(session);
        let approval = self.approvals.get(session).ok();
        let error = self.errors.get(session).ok();
        let mut projection = self.transcripts.read(session, |conversation| {
            ChatProjection::new(
                agent_id,
                &conversation.messages,
                &conversation.created_at,
                state,
                approval.as_deref(),
                error.as_deref(),
                turn_meta,
                profile,
                user_profile,
                meta,
                queue,
                self.queued.snapshot(session),
                imported,
                &imported_messages,
                title,
                name.as_str(),
                transcript_loading,
                choice,
                viewport,
                &conversation.event_ids,
            )
        });
        if let Ok(preparation) = self.preparation.get(session) {
            projection.prepare(&preparation);
        }
        if let Ok(authentication) = self.authentication.get(session) {
            projection.authenticate(&authentication);
        }
        projection.snapshot.setup_pending = self.setup.contains(session);
        projection
    }

    pub(super) fn session_context(
        turn_meta: Option<&Ref<'_, AgentTurnMeta>>,
        profile: Option<&Ref<'_, Profile>>,
        imported: Option<&Ref<'_, ImportedConversation>>,
        title: Option<&Ref<'_, AgentConversationTitle>>,
        user_profile: Option<&Profile>,
        meta: Option<&Ref<'_, PageMetadata>>,
        choice: Option<&Ref<'_, PendingAgentChoice>>,
    ) -> [bool; 7] {
        [
            turn_meta.is_some(),
            profile.is_some(),
            imported.is_some(),
            title.is_some(),
            user_profile.is_some(),
            meta.is_some(),
            choice.is_some(),
        ]
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn context_changed(
        user_moved: bool,
        loading_changed: bool,
        agent_id: &Ref<'_, AgentId>,
        name: &Ref<'_, Name>,
        state: &Ref<'_, RunState>,
        turn_meta: Option<&Ref<'_, AgentTurnMeta>>,
        profile: Option<&Ref<'_, Profile>>,
        imported: Option<&Ref<'_, ImportedConversation>>,
        title: Option<&Ref<'_, AgentConversationTitle>>,
    ) -> bool {
        user_moved
            || loading_changed
            || agent_id.is_changed()
            || name.is_changed()
            || state.is_changed()
            || turn_meta.is_some_and(|meta| meta.is_changed())
            || profile.is_some_and(|profile| profile.is_changed())
            || imported.is_some_and(|imported| imported.is_changed())
            || title.is_some_and(|title| title.is_changed())
    }
}
