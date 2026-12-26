use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::collections::HashSet;
use vmux_ecs::CreatedAt;
use vmux_ecs::team::Profile;
use vmux_ecs::time::{Clock, Deadline};
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, ConversationEvent, EventIdentity,
    MessageContent, PromptQueue, RunState,
};

use super::context::{ConversationSources, SessionRunDetails};
use super::publish::{PendingUpdate, PushViews};
use super::{PushSchedule, PushState, StreamFlush};
use crate::host::{HandoffEvent, ImportedConversation};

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

pub(super) struct PushPass<'a> {
    pub(super) changed_transcripts: &'a HashSet<Entity>,
    pub(super) loading_changes: &'a HashSet<Entity>,
    pub(super) user_profile: Option<&'a Profile>,
    pub(super) user_moved: bool,
    pub(super) now: std::time::Instant,
}

#[derive(SystemParam)]
pub(super) struct TranscriptChanges<'w, 's> {
    changed_events: Query<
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
    changed_handoffs: Query<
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
    loading_started: Query<'w, 's, Entity, Added<vmux_session::TranscriptLoading>>,
    loading_finished: RemovedComponents<'w, 's, vmux_session::TranscriptLoading>,
    setup_started: Query<'w, 's, Entity, Added<vmux_session::SetupPending>>,
    setup_finished: RemovedComponents<'w, 's, vmux_session::SetupPending>,
}

impl TranscriptChanges<'_, '_> {
    pub(super) fn drain(&mut self) -> (HashSet<Entity>, HashSet<Entity>) {
        let mut transcripts = HashSet::new();
        for parent in &self.changed_events {
            transcripts.insert(parent.parent());
        }
        for parent in &self.changed_handoffs {
            transcripts.insert(parent.parent());
        }
        let mut loading = HashSet::new();
        for session in &self.loading_started {
            loading.insert(session);
        }
        for session in self.loading_finished.read() {
            loading.insert(session);
        }
        for session in &self.setup_started {
            loading.insert(session);
        }
        for session in self.setup_finished.read() {
            loading.insert(session);
        }
        (transcripts, loading)
    }
}

#[derive(SystemParam)]
pub(super) struct PushScheduleState<'w, 's> {
    pub(super) pushes: Query<'w, 's, &'static mut PushState>,
    pub(super) deadlines: Query<'w, 's, (), With<Deadline<StreamFlush>>>,
    pub(super) clock: Option<Res<'w, Clock>>,
}

impl PushScheduleState<'_, '_> {
    pub(super) fn collect_session(
        &mut self,
        item: &SessionRow<'_>,
        pass: &PushPass<'_>,
        details: &SessionRunDetails<'_, '_>,
        sources: &ConversationSources<'_, '_>,
        views: &PushViews<'_, '_>,
        updates: &mut Vec<PendingUpdate>,
    ) {
        let sid = item.0;
        let Ok(mut push) = self.pushes.get_mut(sid) else {
            return;
        };
        let conv_changed = item.10.as_ref().is_some_and(|c| c.is_changed())
            || pass.changed_transcripts.contains(&sid);
        let details_changed = pass.loading_changes.contains(&sid) || details.changed(sid);
        let ctx_changed =
            SessionRunDetails::context_changed(pass.user_moved || details_changed, item);
        let moved = ctx_changed || item.6.is_changed();
        if !moved && !conv_changed && !push.pending {
            return;
        }
        let target_views = views.find_views(sid);
        if target_views.is_empty() {
            push.pending = true;
            return;
        }
        let mut any_full = false;
        let elapsed = push
            .last
            .map(|last| pass.now.saturating_duration_since(last));
        let due = PushSchedule::new(matches!(*item.3, RunState::Streaming), moved, elapsed).due();
        for (webview, stack) in target_views {
            let page_meta = views.stacks.get(stack).ok().and_then(|(_, _, _, m)| m);
            let choice = views.choices.get(webview).ok();
            let ctx = SessionRunDetails::session_context(
                item,
                pass.user_profile,
                page_meta.as_ref(),
                choice.as_ref(),
            );
            let init = views.bindings.iter().any(|(_, parent, target)| {
                parent.parent() == webview && vmux_ecs::EntityTargetOps(*target).entity() == sid
            });
            let state_changed = ctx_changed
                || conv_changed
                || page_meta.as_ref().is_some_and(|m| m.is_changed())
                || choice.as_ref().is_some_and(|c| c.is_changed());
            let (queue_paused, projection) = if item.6.is_changed()
                && !state_changed
                && !push.pending
                && init
                && views.synced.contains(webview)
                && ctx == push.context
            {
                (Some(item.6.paused), None)
            } else if !due {
                push.pending = true;
                continue;
            } else {
                any_full = true;
                (
                    None,
                    Some(sources.project_row(
                        details,
                        item,
                        pass.user_profile,
                        page_meta.as_deref(),
                        choice.as_deref(),
                        init,
                    )),
                )
            };
            updates.push(PendingUpdate {
                session: sid,
                webview,
                queue_paused,
                projection,
                initialized: init,
                context: ctx,
                now: pass.now,
            });
        }
        if any_full {
            push.pending = false;
        }
    }
}
