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
    ) -> Vec<PreparedUpdate> {
        let (sid, aid, name, state, meta, prof, queue, imp, title, loading, children) = item;
        let Ok(mut push) = pushes.get_mut(sid) else {
            return Vec::new();
        };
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
            return Vec::new();
        }
        let views = self.find_views(sid);
        if views.is_empty() {
            push.pending = true;
            return Vec::new();
        }
        let now = std::time::Instant::now();
        let mut results = Vec::with_capacity(views.len());
        let mut any_full = false;
        let elapsed = push.last.map(|last| now.saturating_duration_since(last));
        let due = super::PushSchedule {
            streaming: matches!(*state, RunState::Streaming),
            urgent: moved,
            elapsed,
        }
        .due();
        for (webview, stack) in views {
            let page_meta = self.stacks.get(stack).ok().and_then(|(_, _, _, m)| m);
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
                results.push(update);
                continue;
            }
            if !due {
                push.pending = true;
                continue;
            }
            any_full = true;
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
            results.push((sid, webview, None, Some(projection), init, ctx, now));
        }
        if any_full {
            push.pending = false;
        }
        results
    }
}
