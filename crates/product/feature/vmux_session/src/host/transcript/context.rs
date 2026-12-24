use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_ecs::team::Profile;
use vmux_session::{AgentConversationTitle, AgentTurnMeta};

use super::push::{PushWorld, SessionRow};
use super::{ChatProjection, ChatProjectionInput};
use crate::host::{ImportedConversation, PendingAgentChoice};

impl PushWorld<'_, '_> {
    pub(super) fn project_session(
        &self,
        item: &SessionRow<'_>,
        user_profile: Option<&Profile>,
        meta: Option<&PageMetadata>,
        choice: Option<&PendingAgentChoice>,
        initialized: bool,
    ) -> ChatProjection {
        let (
            session,
            agent_id,
            name,
            state,
            turn_meta,
            profile,
            queue,
            imported,
            title,
            transcript_loading,
            _,
        ) = item;
        let session = *session;
        let viewport = (!initialized)
            .then(|| self.viewports.get(session).ok())
            .flatten();
        let imported_messages = self.handoffs.messages(session);
        let approval = self.approvals.get(session).ok();
        let error = self.errors.get(session).ok();
        let mut projection = self.transcripts.read(session, |conversation| {
            ChatProjection::from(ChatProjectionInput {
                agent_id,
                messages: &conversation.messages,
                message_times: &conversation.created_at,
                state,
                run_approval: approval.as_deref(),
                run_error: error.as_deref(),
                turn_meta: turn_meta.as_deref(),
                profile: profile.as_deref(),
                user_profile,
                meta,
                queue,
                queued: self.queued.snapshot(session),
                imported: imported.as_deref(),
                imported_messages: &imported_messages,
                conversation_title: title.as_deref(),
                fallback_title: name.as_str(),
                transcript_loading: *transcript_loading,
                choice,
                viewport,
                event_ids: &conversation.event_ids,
            })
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

    pub(super) fn context_changed(external_changed: bool, item: &SessionRow<'_>) -> bool {
        let (_, agent_id, name, state, turn_meta, profile, _, imported, title, _, _) = item;
        external_changed
            || agent_id.is_changed()
            || name.is_changed()
            || state.is_changed()
            || turn_meta.as_ref().is_some_and(|meta| meta.is_changed())
            || profile.as_ref().is_some_and(|profile| profile.is_changed())
            || imported
                .as_ref()
                .is_some_and(|imported| imported.is_changed())
            || title.as_ref().is_some_and(|title| title.is_changed())
    }
}
