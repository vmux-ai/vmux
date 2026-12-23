use bevy_ecs::prelude::*;

use super::push::PushWorld;
use super::{ChatProjection, PushState};
use crate::host::ChatAttachmentHydrationRequest;
use crate::host::media::hydration::AttachmentHydrator;
use crate::state::ChatUiState;
use vmux_ecs::UiStateWrite;

impl PushWorld<'_, '_> {
    pub(super) fn publish_updates(
        &mut self,
        updates: Vec<(
            Entity,
            Entity,
            Option<bool>,
            Option<ChatProjection>,
            bool,
            [bool; 7],
            std::time::Instant,
        )>,
        pushes: &mut Query<&mut PushState>,
        commands: &mut Commands,
    ) {
        for (session, webview, queue_paused, projection, initialized, context, now) in updates {
            let Ok(mut push) = pushes.get_mut(session) else {
                continue;
            };
            if let Some(paused) = queue_paused {
                if self.publish_queue_only(webview, session, paused, commands) {
                    push.last = Some(now);
                }
                continue;
            }
            if let Some(projection) = projection {
                if self.publish_full(webview, session, initialized, projection, commands) {
                    push.context = context;
                    push.last = Some(now);
                } else {
                    push.pending = true;
                }
            }
        }
    }

    fn publish_queue_only(
        &mut self,
        webview: Entity,
        session: Entity,
        paused: bool,
        commands: &mut Commands,
    ) -> bool {
        let Ok((transcript, mut snapshot, attachments)) = self.chat_views.get_mut(webview) else {
            return false;
        };
        snapshot.0.queued = self.queued.snapshot(session);
        snapshot.0.paused = paused;
        AttachmentHydrator::hydrate_snapshot(attachments, &mut snapshot.0);
        commands.trigger(UiStateWrite::<ChatUiState>::from_event(
            webview,
            &snapshot.0,
        ));
        let paths =
            AttachmentHydrator::hydration_paths(attachments, &transcript.state, &snapshot.0);
        if !paths.is_empty() {
            commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
        }
        true
    }
}
