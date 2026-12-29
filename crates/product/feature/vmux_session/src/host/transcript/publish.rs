use std::time::Instant;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_contract::team::{Profile, User};
use vmux_ecs::{EntityTarget, UiStateWrite};
use vmux_session::{MessageContent, QueuedPromptReads, Session, SessionId, Transcripts};

use super::context::{ProjectChatView, SessionProjectRow};
use super::ready::{MergedTranscriptTail, ReplacedTranscriptTail};
use super::{Binding, ChatProjection, ChatProjectionInput, PushState};
use crate::event::{ChatAttachments, ChatSnapshot, ChatViewport, ChatViewportState};
use crate::host::media::hydration::{HydratedSnapshot, HydratedTranscript, HydrationPaths};
use crate::host::{
    AttachmentHydrationRequest, ChatAttachmentProjection, ChatSnapshotProjection, ChatSynced,
    ChatTranscriptProjection, HandoffEvent, SessionHandoffMessages, SessionView, TranscriptTail,
};
use crate::state::{ChatUiState, ChatUiStatePatch};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project)
            .add_observer(send_queue_only)
            .add_observer(send_full)
            .add_observer(send_ready);
    }
}

fn project(
    event: On<ProjectChatView>,
    sessions: Query<SessionProjectRow>,
    transcripts: Transcripts,
    handoffs: Query<(&ChildOf, &vmux_ecs::Order, &MessageContent), With<HandoffEvent>>,
    queued: QueuedPromptReads,
    user_profiles: Query<&Profile, With<User>>,
    mut commands: Commands,
) {
    let Ok(row) = sessions.get(event.session) else {
        return;
    };
    let user_profile = user_profiles.single().ok();
    let viewport = row.viewport.copied();
    let include_viewport = event.ready_sync || !event.initialized;
    let active_viewport = include_viewport.then_some(viewport).flatten();
    let imported_messages = SessionHandoffMessages::from((event.session, handoffs.iter())).0;
    let mut projection = transcripts.read(event.session, |conversation| {
        ChatProjection::from(ChatProjectionInput {
            agent_id: &row.agent_id,
            messages: &conversation.messages,
            message_times: &conversation.created_at,
            state: &row.state,
            run_approval: row.approval.as_deref(),
            run_error: row.error.as_deref(),
            turn_meta: row.turn_meta.as_deref(),
            profile: row.profile.as_deref(),
            user_profile,
            meta: event.meta.as_ref(),
            queue: &row.queue,
            queued: queued.snapshot(event.session),
            imported: row.imported.as_deref(),
            imported_messages: &imported_messages,
            conversation_title: row.title.as_deref(),
            fallback_title: row.name.as_str(),
            transcript_loading: row.loading,
            choice: event.choice.as_ref(),
            viewport: active_viewport.as_ref(),
            event_ids: &conversation.event_ids,
        })
    });
    if let Some(preparation) = row.preparation.as_deref()
        && preparation.phase != crate::PreparationPhase::Inactive
    {
        projection.snapshot.status = if preparation.phase == crate::PreparationPhase::Installing {
            "installing"
        } else {
            "preparing"
        }
        .into();
        projection.snapshot.error = preparation.detail.clone();
        projection.snapshot.install_percent = preparation.percent;
    }
    if let Some(authentication) = row.authentication.as_deref()
        && authentication.active
    {
        projection.snapshot.status = "authentication".into();
        projection.snapshot.authentication_methods = authentication.methods.clone();
        projection.snapshot.authentication_pending = authentication.pending;
    }
    projection.snapshot.setup_pending = row.setup;
    if event.ready_sync {
        commands.trigger(PublishReadyView {
            webview: event.webview,
            session: event.session,
            snapshot: Some(projection.snapshot),
            transcript: Some(projection.transcript),
            viewport,
        });
    } else if let Some(now) = event.now {
        commands.trigger(PublishFullView {
            webview: event.webview,
            session: event.session,
            projection: Some(projection),
            viewport,
            initialized: event.initialized,
            context: event.context,
            now,
        });
    }
}

#[derive(EntityEvent)]
pub(super) struct PublishQueueOnly {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) session: Entity,
    pub(super) paused: bool,
    pub(super) now: Instant,
}

#[derive(EntityEvent)]
pub(super) struct PublishFullView {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) session: Entity,
    pub(super) projection: Option<ChatProjection>,
    pub(super) viewport: Option<ChatViewport>,
    pub(super) initialized: bool,
    pub(super) context: [bool; 7],
    pub(super) now: Instant,
}

#[derive(EntityEvent)]
pub(super) struct PublishReadyView {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) session: Entity,
    pub(super) snapshot: Option<ChatSnapshot>,
    pub(super) transcript: Option<TranscriptTail>,
    pub(super) viewport: Option<ChatViewport>,
}

fn send_queue_only(
    event: On<PublishQueueOnly>,
    mut chat_views: Query<
        (
            &ChatTranscriptProjection,
            &mut ChatSnapshotProjection,
            Option<&ChatAttachmentProjection>,
        ),
        (With<SessionView>, Without<vmux_ecs::UiIpcBlocked>),
    >,
    queued: QueuedPromptReads,
    mut pushes: Query<&mut PushState>,
    mut commands: Commands,
) {
    type Write = UiStateWrite<ChatUiState>;
    let Ok((transcript, mut snapshot, attachments)) = chat_views.get_mut(event.webview) else {
        return;
    };
    snapshot.0.queued = queued.snapshot(event.session);
    snapshot.0.paused = event.paused;
    let paths = attachments.map(|a| {
        let _ = HydratedSnapshot::from((a, &mut snapshot.0));
        Vec::from(HydrationPaths(a, &transcript.state, &snapshot.0))
    });
    commands.trigger(Write::from_event(event.webview, &snapshot.0));
    if let Some(paths) = paths.filter(|paths| !paths.is_empty()) {
        commands.trigger(AttachmentHydrationRequest {
            webview: event.webview,
            paths,
        });
    }
    if let Ok(mut push) = pushes.get_mut(event.session) {
        push.last = Some(event.now);
    }
}

fn send_full(
    mut event: On<PublishFullView>,
    mut chat_views: Query<
        (
            &mut ChatTranscriptProjection,
            &mut ChatSnapshotProjection,
            Option<&ChatAttachmentProjection>,
        ),
        (With<SessionView>, Without<vmux_ecs::UiIpcBlocked>),
    >,
    bindings: Query<(Entity, &ChildOf, &EntityTarget<Session>), With<Binding>>,
    session_ids: Query<&SessionId, With<Session>>,
    mut pushes: Query<&mut PushState>,
    mut commands: Commands,
) {
    type Write = UiStateWrite<ChatUiState>;
    let update = event.event_mut();
    let Some(mut projection) = update.projection.take() else {
        return;
    };
    let (webview, session, initialized) = (update.webview, update.session, update.initialized);
    let Ok((mut transcript, mut snapshot, attachments)) = chat_views.get_mut(webview) else {
        if let Ok(mut push) = pushes.get_mut(session) {
            push.pending = true;
        }
        return;
    };
    let mut transcript_changed = if initialized {
        MergedTranscriptTail::from((&mut *transcript, projection.transcript)).0
    } else {
        ReplacedTranscriptTail::from((&mut *transcript, projection.transcript)).0
    };
    if let Some(a) = attachments {
        transcript_changed |= HydratedTranscript::from((a, &mut transcript.state)).0;
        let _ = HydratedSnapshot::from((a, &mut projection.snapshot));
    }
    snapshot.0 = projection.snapshot;
    if !initialized && let Ok(session_id) = session_ids.get(session) {
        let patch = ChatUiStatePatch {
            viewport: Some(ChatViewportState {
                session: session_id.0.clone(),
                position: update.viewport,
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
        .map(|a| Vec::from(HydrationPaths(a, &transcript.state, &snapshot.0)))
        .filter(|paths| !paths.is_empty())
    {
        commands.trigger(AttachmentHydrationRequest { webview, paths });
    }
    if !initialized {
        for (binding, parent, _) in &bindings {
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
    if let Ok(mut push) = pushes.get_mut(session) {
        push.context = update.context;
        push.last = Some(update.now);
    }
}

fn send_ready(
    mut event: On<PublishReadyView>,
    mut chat_views: Query<(
        &mut ChatTranscriptProjection,
        &mut ChatSnapshotProjection,
        Option<&ChatAttachmentProjection>,
    )>,
    bindings: Query<(Entity, &ChildOf, &EntityTarget<Session>), With<Binding>>,
    session_ids: Query<&SessionId, With<Session>>,
    mut commands: Commands,
) {
    type Write = UiStateWrite<ChatUiState>;
    let update = event.event_mut();
    let (Some(mut next_snapshot), Some(next_transcript)) =
        (update.snapshot.take(), update.transcript.take())
    else {
        return;
    };
    let (webview, session_entity) = (update.webview, update.session);
    let Ok((mut transcript, mut snapshot, attachments)) = chat_views.get_mut(webview) else {
        return;
    };
    let already_bound = bindings.iter().any(|(_, parent, target)| {
        parent.parent() == webview && vmux_ecs::EntityTargetOps(*target).entity() == session_entity
    });
    if already_bound {
        let _ = MergedTranscriptTail::from((&mut *transcript, next_transcript));
    } else {
        let _ = ReplacedTranscriptTail::from((&mut *transcript, next_transcript));
    }
    if let Some(attachments) = attachments {
        let _ = HydratedTranscript::from((attachments, &mut transcript.state));
        let _ = HydratedSnapshot::from((attachments, &mut next_snapshot));
    }
    snapshot.0 = next_snapshot;
    let session = session_ids
        .get(session_entity)
        .map(|id| id.0.clone())
        .unwrap_or_default();
    let viewport_patch = ChatUiStatePatch {
        viewport: Some(ChatViewportState {
            session,
            position: update.viewport,
        }),
        ..Default::default()
    };
    commands.trigger(Write::from_event(webview, &viewport_patch));
    commands.trigger(Write::from_event(webview, &snapshot.0));
    commands.trigger(Write::from_event(webview, &transcript.state));
    let attachment_patch = ChatAttachments {
        attachments: attachments.map(|a| a.selected.clone()).unwrap_or_default(),
    };
    commands.trigger(Write::from_event(webview, &attachment_patch));
    if let Some(attachments) = attachments {
        let paths = Vec::from(HydrationPaths(attachments, &transcript.state, &snapshot.0));
        if !paths.is_empty() {
            commands.trigger(AttachmentHydrationRequest { webview, paths });
        }
    }
    commands.entity(webview).insert(ChatSynced);
    if !already_bound {
        for (binding, parent, _) in &bindings {
            if parent.parent() == webview {
                commands.entity(binding).despawn();
            }
        }
        commands.spawn((
            EntityTarget::<Session>::new(session_entity),
            ChildOf(webview),
            Binding,
        ));
    }
}
