use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::team::{Profile, User};
use vmux_ecs::{CreatedAt, EntityTarget, PageMetadata};
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, ConversationEvent, EventIdentity,
    MessageContent, PromptQueue, QueuedPromptReads, RunState, Session, SessionId, Transcripts,
};

use super::{Binding, PushState};
use crate::event::ChatViewport;
use crate::host::{
    ChatAttachmentProjection, ChatSnapshotProjection, ChatSynced, ChatTranscriptProjection,
    HandoffEvent, ImportedConversation, PendingAgentChoice, SessionView,
};

pub(super) type SessionRow<'a> = (
    Entity,
    Ref<'a, AgentId>,
    Ref<'a, Name>,
    Ref<'a, RunState>,
    Option<Ref<'a, AgentTurnMeta>>,
    Option<Ref<'a, Profile>>,
    Ref<'a, PromptQueue>,
    Option<Ref<'a, ImportedConversation>>,
    Option<Ref<'a, AgentConversationTitle>>,
    bool,
    Option<Ref<'a, Children>>,
);

pub(super) struct QueuePushCheck<'a> {
    pub(super) session: Entity,
    pub(super) webview: Entity,
    pub(super) initialized: bool,
    pub(super) state_changed: bool,
    pub(super) push: &'a PushState,
    pub(super) context: [bool; 7],
}

pub(super) type ChangedSession = (
    Entity,
    Ref<'static, AgentId>,
    Ref<'static, Name>,
    Ref<'static, RunState>,
    Option<Ref<'static, AgentTurnMeta>>,
    Option<Ref<'static, Profile>>,
    Ref<'static, PromptQueue>,
    Option<Ref<'static, ImportedConversation>>,
    Option<Ref<'static, AgentConversationTitle>>,
    Has<vmux_session::TranscriptLoading>,
    Option<Ref<'static, Children>>,
);

pub(super) type ProjectionView = (
    &'static mut ChatTranscriptProjection,
    &'static mut ChatSnapshotProjection,
    Option<&'static ChatAttachmentProjection>,
);

#[derive(SystemParam)]
pub(super) struct PushWorld<'w, 's> {
    pub(super) sessions: Query<'w, 's, ChangedSession>,
    pub(super) authentication: Query<'w, 's, Ref<'static, crate::Authentication>>,
    pub(super) preparation: Query<'w, 's, Ref<'static, crate::Preparation>>,
    pub(super) stacks: Query<
        'w,
        's,
        (
            Entity,
            &'static EntityTarget<Session>,
            &'static Children,
            Option<Ref<'static, PageMetadata>>,
        ),
    >,
    pub(super) chat_views:
        Query<'w, 's, ProjectionView, (With<SessionView>, Without<vmux_ecs::UiIpcBlocked>)>,
    pub(super) bindings:
        Query<'w, 's, (Entity, &'static ChildOf, &'static EntityTarget<Session>), With<Binding>>,
    pub(super) session_ids: Query<'w, 's, &'static SessionId, With<Session>>,
    pub(super) viewports: Query<'w, 's, &'static ChatViewport, With<Session>>,
    pub(super) choices: Query<'w, 's, Ref<'static, PendingAgentChoice>>,
    pub(super) synced: Query<'w, 's, (), (With<SessionView>, With<ChatSynced>)>,
    pub(super) user_profiles: Query<'w, 's, Ref<'static, Profile>, With<User>>,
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
    pub(super) changed_events: Query<
        'w,
        's,
        &'static ChildOf,
        (
            With<ConversationEvent>,
            Or<(
                Added<ConversationEvent>,
                Changed<EventIdentity>,
                Changed<MessageContent>,
                Changed<CreatedAt>,
                Changed<vmux_ecs::Order>,
            )>,
        ),
    >,
    pub(super) changed_handoffs: Query<
        'w,
        's,
        &'static ChildOf,
        (
            With<HandoffEvent>,
            Or<(
                Added<HandoffEvent>,
                Changed<MessageContent>,
                Changed<vmux_ecs::Order>,
            )>,
        ),
    >,
    pub(super) loading_started: Query<'w, 's, Entity, Added<vmux_session::TranscriptLoading>>,
    pub(super) loading_finished: RemovedComponents<'w, 's, vmux_session::TranscriptLoading>,
    pub(super) approvals: Query<'w, 's, Ref<'static, crate::RunApproval>>,
    pub(super) errors: Query<'w, 's, Ref<'static, crate::RunError>>,
    pub(super) queued: QueuedPromptReads<'w, 's>,
    pub(super) setup: Query<'w, 's, (), With<vmux_session::SetupPending>>,
    pub(super) setup_started: Query<'w, 's, Entity, Added<vmux_session::SetupPending>>,
    pub(super) setup_finished: RemovedComponents<'w, 's, vmux_session::SetupPending>,
}

impl PushWorld<'_, '_> {
    pub(super) fn find_views(&self, session: Entity) -> Vec<(Entity, Entity)> {
        let mut views = Vec::new();
        for (stack, target, children, _) in &self.stacks {
            if vmux_ecs::EntityTargetOps(*target).entity() != session {
                continue;
            }
            for entity in children.iter() {
                if self.chat_views.contains(entity) {
                    views.push((entity, stack));
                }
            }
        }
        views
    }

    pub(super) fn find_view(&self, session: Entity) -> Option<(Entity, Entity)> {
        self.find_views(session).into_iter().next()
    }

    pub(super) fn has_binding(&self, webview: Entity, session: Entity) -> bool {
        self.bindings.iter().any(|(_, parent, target)| {
            parent.parent() == webview && vmux_ecs::EntityTargetOps(*target).entity() == session
        })
    }

    pub(super) fn rebind(&self, webview: Entity, session: Entity, commands: &mut Commands) {
        for (binding, parent, _) in &self.bindings {
            if parent.parent() == webview {
                commands.entity(binding).despawn();
            }
        }
        commands.spawn((
            EntityTarget::<Session>::new(session),
            ChildOf(webview),
            Binding,
        ));
    }

    pub(super) fn changed_sessions(
        &self,
    ) -> (
        std::collections::HashSet<Entity>,
        std::collections::HashSet<Entity>,
    ) {
        let mut transcripts = std::collections::HashSet::new();
        for parent in &self.changed_events {
            transcripts.insert(parent.parent());
        }
        for parent in &self.changed_handoffs {
            transcripts.insert(parent.parent());
        }
        let mut loading = std::collections::HashSet::new();
        for session in &self.loading_started {
            loading.insert(session);
        }
        for session in &self.setup_started {
            loading.insert(session);
        }
        (transcripts, loading)
    }

    pub(super) fn push_queue_ready(&self, check: &QueuePushCheck<'_>) -> bool {
        !check.state_changed
            && !check.push.pending
            && check.initialized
            && self.synced.contains(check.webview)
            && check.context == check.push.context
    }

    pub(super) fn run_details_changed(&self, session: Entity) -> bool {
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
}
