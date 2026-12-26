use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::team::{Profile, User};
use vmux_ecs::PageMetadata;
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, MessageContent, PromptQueue, QueuedPromptReads,
    RunState, Session, Transcripts,
};

use super::push::SessionRow;
use super::{ChatProjection, ChatProjectionInput};
use crate::event::ChatViewport;
use crate::host::{HandoffEvent, ImportedConversation, PendingAgentChoice, SessionHandoffMessages};

pub(super) struct ProjectionInputs<'a> {
    pub(super) session: Entity,
    pub(super) agent_id: &'a AgentId,
    pub(super) name: &'a Name,
    pub(super) state: &'a RunState,
    pub(super) turn_meta: Option<&'a AgentTurnMeta>,
    pub(super) profile: Option<&'a Profile>,
    pub(super) user_profile: Option<&'a Profile>,
    pub(super) meta: Option<&'a PageMetadata>,
    pub(super) queue: &'a PromptQueue,
    pub(super) imported: Option<&'a ImportedConversation>,
    pub(super) title: Option<&'a AgentConversationTitle>,
    pub(super) transcript_loading: bool,
    pub(super) choice: Option<&'a PendingAgentChoice>,
    pub(super) include_viewport: bool,
}

#[derive(SystemParam)]
pub(super) struct SessionRunDetails<'w, 's> {
    pub(super) approvals: Query<'w, 's, Ref<'static, crate::RunApproval>>,
    pub(super) errors: Query<'w, 's, Ref<'static, crate::RunError>>,
    pub(super) preparation: Query<'w, 's, Ref<'static, crate::Preparation>>,
    pub(super) authentication: Query<'w, 's, Ref<'static, crate::Authentication>>,
    pub(super) setup: Query<'w, 's, (), With<vmux_session::SetupPending>>,
}

impl SessionRunDetails<'_, '_> {
    pub(super) fn changed(&self, session: Entity) -> bool {
        self.approvals
            .get(session)
            .ok()
            .is_some_and(|approval| approval.is_changed())
            || self
                .errors
                .get(session)
                .ok()
                .is_some_and(|error| error.is_changed())
            || self
                .preparation
                .get(session)
                .ok()
                .is_some_and(|preparation| preparation.is_changed())
            || self
                .authentication
                .get(session)
                .ok()
                .is_some_and(|authentication| authentication.is_changed())
    }

    pub(super) fn apply(&self, session: Entity, projection: &mut ChatProjection) {
        if let Ok(preparation) = self.preparation.get(session) {
            projection.prepare(&preparation);
        }
        if let Ok(authentication) = self.authentication.get(session) {
            projection.authenticate(&authentication);
        }
        projection.snapshot.setup_pending = self.setup.contains(session);
    }

    pub(super) fn session_context(
        item: &SessionRow<'_>,
        user_profile: Option<&Profile>,
        meta: Option<&Ref<'_, PageMetadata>>,
        choice: Option<&Ref<'_, PendingAgentChoice>>,
    ) -> [bool; 7] {
        [
            item.4.is_some(),
            item.5.is_some(),
            item.7.is_some(),
            item.8.is_some(),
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

#[derive(SystemParam)]
pub(super) struct ConversationSources<'w, 's> {
    pub(super) transcripts: Transcripts<'w, 's>,
    pub(super) handoffs: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static vmux_ecs::Order,
            &'static MessageContent,
        ),
        With<HandoffEvent>,
    >,
    pub(super) queued: QueuedPromptReads<'w, 's>,
    pub(super) viewports: Query<'w, 's, &'static ChatViewport, With<Session>>,
    pub(super) user_profiles: Query<'w, 's, Ref<'static, Profile>, With<User>>,
}

impl ConversationSources<'_, '_> {
    pub(super) fn project(
        &self,
        details: &SessionRunDetails<'_, '_>,
        inputs: ProjectionInputs<'_>,
    ) -> (ChatProjection, Option<ChatViewport>) {
        let viewport = self.viewports.get(inputs.session).ok().copied();
        let active_viewport = inputs.include_viewport.then_some(viewport).flatten();
        let imported_messages =
            SessionHandoffMessages::from((inputs.session, self.handoffs.iter())).0;
        let approval = details.approvals.get(inputs.session).ok();
        let error = details.errors.get(inputs.session).ok();
        let mut projection = self.transcripts.read(inputs.session, |conversation| {
            ChatProjection::from(ChatProjectionInput {
                agent_id: inputs.agent_id,
                messages: &conversation.messages,
                message_times: &conversation.created_at,
                state: inputs.state,
                run_approval: approval.as_deref(),
                run_error: error.as_deref(),
                turn_meta: inputs.turn_meta,
                profile: inputs.profile,
                user_profile: inputs.user_profile,
                meta: inputs.meta,
                queue: inputs.queue,
                queued: self.queued.snapshot(inputs.session),
                imported: inputs.imported,
                imported_messages: &imported_messages,
                conversation_title: inputs.title,
                fallback_title: inputs.name.as_str(),
                transcript_loading: inputs.transcript_loading,
                choice: inputs.choice,
                viewport: active_viewport.as_ref(),
                event_ids: &conversation.event_ids,
            })
        });
        details.apply(inputs.session, &mut projection);
        (projection, viewport)
    }

    pub(super) fn project_row(
        &self,
        details: &SessionRunDetails<'_, '_>,
        item: &SessionRow<'_>,
        user_profile: Option<&Profile>,
        meta: Option<&PageMetadata>,
        choice: Option<&PendingAgentChoice>,
        initialized: bool,
    ) -> (ChatProjection, Option<ChatViewport>) {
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
        self.project(
            details,
            ProjectionInputs {
                session: *session,
                agent_id,
                name,
                state,
                turn_meta: turn_meta.as_deref(),
                profile: profile.as_deref(),
                user_profile,
                meta,
                queue,
                imported: imported.as_deref(),
                title: title.as_deref(),
                transcript_loading: *transcript_loading,
                choice,
                include_viewport: !initialized,
            },
        )
    }
}
