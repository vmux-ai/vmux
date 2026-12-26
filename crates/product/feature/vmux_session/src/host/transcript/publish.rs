use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{EntityTarget, PageMetadata, UiStateWrite};
use vmux_session::{Session, SessionId};

use super::ready::TranscriptTailMerger;
use super::{Binding, ChatProjection};
use crate::event::{ChatViewport, ChatViewportState, QueuedPromptSnapshot};
use crate::host::media::hydration::AttachmentHydrator;
use crate::host::{
    ChatAttachmentHydrationRequest, ChatAttachmentProjection, ChatSnapshotProjection, ChatSynced,
    ChatTranscriptProjection, PendingAgentChoice, SessionView,
};
use crate::state::{ChatUiState, ChatUiStatePatch};

pub(super) type ProjectionView = (
    &'static mut ChatTranscriptProjection,
    &'static mut ChatSnapshotProjection,
    Option<&'static ChatAttachmentProjection>,
);

pub(super) struct PendingUpdate {
    pub(super) session: Entity,
    pub(super) webview: Entity,
    pub(super) queue_paused: Option<bool>,
    pub(super) projection: Option<(ChatProjection, Option<ChatViewport>)>,
    pub(super) initialized: bool,
    pub(super) context: [bool; 7],
    pub(super) now: std::time::Instant,
}

#[derive(SystemParam)]
pub(super) struct PushViews<'w, 's> {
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
    pub(super) choices: Query<'w, 's, Ref<'static, PendingAgentChoice>>,
    pub(super) synced: Query<'w, 's, (), (With<SessionView>, With<ChatSynced>)>,
}

impl PushViews<'_, '_> {
    pub(super) fn find_views(&self, session: Entity) -> Vec<(Entity, Entity)> {
        let mut views = Vec::new();
        for (stack, target, children, _) in &self.stacks {
            if vmux_ecs::EntityTargetOps(*target).entity() == session {
                views.extend(
                    children
                        .iter()
                        .filter(|entity| self.chat_views.contains(*entity))
                        .map(|entity| (entity, stack)),
                );
            }
        }
        views
    }

    pub(super) fn publish_queue_only(
        &mut self,
        webview: Entity,
        queued: Vec<QueuedPromptSnapshot>,
        paused: bool,
        commands: &mut Commands,
    ) -> bool {
        type Write = UiStateWrite<ChatUiState>;
        let Ok((transcript, mut snapshot, attachments)) = self.chat_views.get_mut(webview) else {
            return false;
        };
        snapshot.0.queued = queued;
        snapshot.0.paused = paused;
        let paths = attachments.map(|a| {
            AttachmentHydrator::hydrate_snapshot(a, &mut snapshot.0);
            AttachmentHydrator::hydration_paths(a, &transcript.state, &snapshot.0)
        });
        commands.trigger(Write::from_event(webview, &snapshot.0));
        if let Some(paths) = paths.filter(|paths| !paths.is_empty()) {
            commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
        }
        true
    }

    pub(super) fn publish_full(
        &mut self,
        update: &mut PendingUpdate,
        commands: &mut Commands,
    ) -> bool {
        type Write = UiStateWrite<ChatUiState>;
        let Some((mut projection, viewport)) = update.projection.take() else {
            return false;
        };
        let (webview, session, initialized) = (update.webview, update.session, update.initialized);
        let Ok((mut transcript, mut snapshot, attachments)) = self.chat_views.get_mut(webview)
        else {
            return false;
        };
        let mut transcript_changed = if initialized {
            TranscriptTailMerger::merge(&mut transcript, projection.transcript)
        } else {
            TranscriptTailMerger::replace(&mut transcript, projection.transcript)
        };
        if let Some(a) = attachments {
            transcript_changed |= AttachmentHydrator::hydrate_transcript(a, &mut transcript.state);
            AttachmentHydrator::hydrate_snapshot(a, &mut projection.snapshot);
        }
        snapshot.0 = projection.snapshot;
        if !initialized && let Ok(session_id) = self.session_ids.get(session) {
            let patch = ChatUiStatePatch {
                viewport: Some(ChatViewportState {
                    session: session_id.0.clone(),
                    position: viewport,
                }),
                ..Default::default()
            };
            commands.trigger(Write::from_event(webview, &patch));
        }
        commands.trigger(Write::from_event(webview, &snapshot.0));
        if transcript_changed {
            commands.trigger(Write::from_event(webview, &transcript.state));
        }
        if let Some(paths) = attachments
            .map(|a| AttachmentHydrator::hydration_paths(a, &transcript.state, &snapshot.0))
            .filter(|paths| !paths.is_empty())
        {
            commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
        }
        if !initialized {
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
        true
    }
}
