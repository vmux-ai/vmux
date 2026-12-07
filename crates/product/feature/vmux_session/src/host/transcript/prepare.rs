use bevy::prelude::*;
use vmux_ecs::team::Profile;
use vmux_session::{AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, RunState};

use super::push::PushWorld;
use super::{ChatProjection, PushState};
use crate::host::ImportedConversation;

type PreparedUpdate = (
    Entity,
    Entity,
    Option<bool>,
    Option<ChatProjection>,
    bool,
    [bool; 7],
    std::time::Instant,
);

type SessionRow<'a> = (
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

impl PushWorld<'_, '_> {
    pub(super) fn prepare_session_update(
        &self,
        item: SessionRow<'_>,
        user_profile: Option<&Profile>,
        user_moved: bool,
        pushes: &mut Query<&mut PushState>,
        changed_transcripts: &std::collections::HashSet<Entity>,
        loading_changes: &std::collections::HashSet<Entity>,
    ) -> Option<PreparedUpdate> {
        let (sid, aid, name, state, meta, prof, queue, imp, title, loading, children) = item;
        let mut push = pushes.get_mut(sid).ok()?;
        let conv_changed =
            children.as_ref().is_some_and(|c| c.is_changed()) || changed_transcripts.contains(&sid);
        let details = loading_changes.contains(&sid) || self.run_details_changed(sid);
        let ctx_changed = Self::context_changed(
            user_moved,
            details,
            &aid,
            &name,
            &state,
            meta.as_ref(),
            prof.as_ref(),
            imp.as_ref(),
            title.as_ref(),
        );
        let moved = ctx_changed || queue.is_changed();
        if !moved && !conv_changed && !push.pending {
            return None;
        }
        let Some((webview, page_meta)) = self.find_view(sid) else {
            push.pending = true;
            return None;
        };
        let now = std::time::Instant::now();
        let choice = self.choices.get(webview).ok();
        let ctx = Self::session_context(
            meta.as_ref(),
            prof.as_ref(),
            imp.as_ref(),
            title.as_ref(),
            user_profile,
            page_meta.as_ref(),
            choice.as_ref(),
        );
        let init = self.has_binding(webview, sid);
        if let Some(update) = self.queue_only_update(
            sid,
            webview,
            &queue,
            init,
            ctx_changed,
            conv_changed,
            &push,
            ctx,
            page_meta.as_ref(),
            choice.as_ref(),
            now,
        ) {
            return Some(update);
        }
        let elapsed = push.last.map(|last| now.saturating_duration_since(last));
        if !PushState::due(matches!(*state, RunState::Streaming), moved, elapsed) {
            push.pending = true;
            return None;
        }
        push.pending = false;
        let projection = self.project_session(
            sid,
            &aid,
            &name,
            &state,
            meta.as_deref(),
            prof.as_deref(),
            user_profile,
            page_meta.as_deref(),
            &queue,
            imp.as_deref(),
            title.as_deref(),
            loading,
            choice.as_deref(),
            init,
        );
        Some((sid, webview, None, Some(projection), init, ctx, now))
    }
}
