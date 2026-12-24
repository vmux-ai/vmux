use bevy_ecs::prelude::*;
use vmux_session::PromptQueue;

use super::push::{PushWorld, QueuePushCheck};
use super::{ChatProjection, PushState};

impl PushWorld<'_, '_> {
    pub(super) fn collect_updates(
        &self,
        pushes: &mut Query<&mut PushState>,
        changed_transcripts: &std::collections::HashSet<Entity>,
        loading_changes: &std::collections::HashSet<Entity>,
        now: std::time::Instant,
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
            updates.extend(self.prepare_session_update(
                item,
                user_profile.as_deref(),
                user_moved,
                pushes,
                changed_transcripts,
                loading_changes,
                now,
            ));
        }
        updates
    }

    pub(super) fn queue_only_update(
        &self,
        queue: &Ref<'_, PromptQueue>,
        check: &QueuePushCheck<'_>,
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
        if queue.is_changed() && self.push_queue_ready(check) {
            Some((
                check.session,
                check.webview,
                Some(queue.paused),
                None,
                check.initialized,
                check.context,
                now,
            ))
        } else {
            None
        }
    }
}
