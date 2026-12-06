use bevy::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_session::PromptQueue;

use super::push::PushWorld;
use super::{ChatProjection, PushState};
use crate::host::PendingAgentChoice;

impl PushWorld<'_, '_> {
    #[allow(clippy::type_complexity)]
    pub(super) fn collect_updates(
        &self,
        pushes: &mut Query<&mut PushState>,
        changed_transcripts: &std::collections::HashSet<Entity>,
        loading_changes: &std::collections::HashSet<Entity>,
    ) -> Vec<(
        Entity,
        Entity,
        Option<bool>,
        Option<ChatProjection>,
        bool,
        [bool; 7],
        std::time::Instant,
    )> {
        let user_profile = self.user_profiles.single().ok();
        let user_moved = user_profile
            .as_ref()
            .is_some_and(|profile| profile.is_changed());
        let mut updates = Vec::new();
        for item in &self.sessions {
            if let Some(update) = self.prepare_session_update(
                item,
                user_profile.as_deref(),
                user_moved,
                pushes,
                changed_transcripts,
                loading_changes,
            ) {
                updates.push(update);
            }
        }
        updates
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_only_update(
        &self,
        session: Entity,
        webview: Entity,
        queue: &Ref<'_, PromptQueue>,
        initialized: bool,
        context_changed: bool,
        conversation_changed: bool,
        push: &PushState,
        context: [bool; 7],
        meta: Option<&Ref<'_, PageMetadata>>,
        choice: Option<&Ref<'_, PendingAgentChoice>>,
        now: std::time::Instant,
    ) -> Option<(
        Entity,
        Entity,
        Option<bool>,
        Option<ChatProjection>,
        bool,
        [bool; 7],
        std::time::Instant,
    )> {
        if queue.is_changed()
            && self.push_queue_ready(
                webview,
                initialized,
                context_changed,
                conversation_changed,
                push,
                context,
                meta,
                choice,
            )
        {
            Some((
                session,
                webview,
                Some(queue.paused),
                None,
                initialized,
                context,
                now,
            ))
        } else {
            None
        }
    }
}
