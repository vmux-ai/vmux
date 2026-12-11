use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::team::{Profile, User};
use vmux_ecs::{EntityTarget, PageMetadata};
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, QueuedPromptReads, RunState,
    Session, SessionId, Transcripts,
};

use super::push::PushWorld;
use super::{Binding, ChatProjection, ReadySet};
use crate::event::{ChatViewport, ChatViewportState};
use crate::host::{
    ChatAttachmentHydrationRequest, ChatAttachmentProjection, ChatSnapshotProjection, ChatSynced,
    ChatTranscriptProjection, HandoffMessages, ImportedConversation, PendingAgentChoice,
    SessionView,
};

pub(super) struct ReadyPlugin;

impl Plugin for ReadyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset_synced)
            .add_systems(Update, sync_views.in_set(ReadySet));
    }
}

impl PushWorld<'_, '_> {
    pub(super) fn publish_full(
        &mut self,
        webview: Entity,
        session: Entity,
        initialized: bool,
        mut projection: ChatProjection,
        commands: &mut Commands,
    ) -> bool {
        let Ok((mut transcript, mut snapshot, attachments)) = self.chat_views.get_mut(webview)
        else {
            return false;
        };
        let mut transcript_changed = if initialized {
            crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
                .merge_tail(projection.transcript)
        } else {
            crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
                .replace_tail(projection.transcript)
        };
        transcript_changed |=
            crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
                .hydrate_transcript(&mut transcript.state);
        crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydrate_snapshot(&mut projection.snapshot);
        snapshot.0 = projection.snapshot;
        if !initialized && let Ok(session_id) = self.session_ids.get(session) {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                    webview,
                    &crate::state::ChatUiStatePatch {
                        viewport: Some(ChatViewportState {
                            session: session_id.0.clone(),
                            position: self.viewports.get(session).ok().copied(),
                        }),
                        ..Default::default()
                    },
                ),
            );
        }
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &snapshot.0),
        );
        if transcript_changed {
            commands.trigger(
                vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                    webview,
                    &transcript.state,
                ),
            );
        }
        let paths = crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydration_paths(&transcript.state, &snapshot.0);
        if !paths.is_empty() {
            commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
        }
        if !initialized {
            self.rebind(webview, session, commands);
        }
        true
    }
}

type ReadyViewFilter = (
    With<SessionView>,
    With<vmux_ecs::page::PageReady>,
    Without<ChatSynced>,
);

#[derive(SystemParam)]
struct ReadyWorld<'w, 's> {
    setup: Query<'w, 's, (), With<vmux_session::SetupPending>>,
    targets: super::super::session::SessionViews<'w, 's>,
    child_of: Query<'w, 's, &'static ChildOf>,
    metadata: Query<'w, 's, &'static PageMetadata>,
    sessions: Query<'w, 's, SessionProjection>,
    authentication: Query<'w, 's, &'static crate::Authentication>,
    preparation: Query<'w, 's, &'static crate::Preparation>,
    transcripts: Transcripts<'w, 's>,
    handoffs: HandoffMessages<'w, 's>,
    choices: Query<'w, 's, &'static PendingAgentChoice>,
    user_profiles: Query<'w, 's, &'static Profile, With<User>>,
    viewports: Query<'w, 's, &'static ChatViewport, With<Session>>,
    session_ids: Query<'w, 's, &'static SessionId, With<Session>>,
    approvals: Query<'w, 's, &'static crate::RunApproval>,
    errors: Query<'w, 's, &'static crate::RunError>,
    queued: QueuedPromptReads<'w, 's>,
}

impl ReadyWorld<'_, '_> {
    fn project(
        &self,
        webview: Entity,
        session_entity: Entity,
    ) -> Option<(ChatProjection, Option<ChatViewport>)> {
        let user_profile = self.user_profiles.single().ok();
        let stack = self
            .child_of
            .get(webview)
            .map(ChildOf::parent)
            .unwrap_or(Entity::PLACEHOLDER);
        let (agent_id, name, state, turn_meta, profile, queue, imported, title, transcript_loading) =
            self.sessions.get(session_entity).ok()?;
        let meta = self.metadata.get(stack).ok();
        let choice = self.choices.get(webview).ok();
        let viewport = self.viewports.get(session_entity).ok().copied();
        let approval = self.approvals.get(session_entity).ok();
        let error = self.errors.get(session_entity).ok();
        let imported_messages = self.handoffs.messages(session_entity);
        let mut projection = self.transcripts.read(session_entity, |conversation| {
            ChatProjection::new(
                agent_id,
                &conversation.messages,
                &conversation.created_at,
                state,
                approval,
                error,
                turn_meta,
                profile,
                user_profile,
                meta,
                queue,
                self.queued.snapshot(session_entity),
                imported,
                &imported_messages,
                title,
                name.as_str(),
                transcript_loading,
                choice,
                viewport.as_ref(),
                &conversation.event_ids,
            )
        });
        if let Ok(preparation) = self.preparation.get(session_entity) {
            projection.prepare(preparation);
        }
        if let Ok(authentication) = self.authentication.get(session_entity) {
            projection.authenticate(authentication);
        }
        projection.snapshot.setup_pending = self.setup.contains(session_entity);
        Some((projection, viewport))
    }
}

type SessionProjection = (
    &'static AgentId,
    &'static Name,
    &'static RunState,
    Option<&'static AgentTurnMeta>,
    Option<&'static Profile>,
    &'static PromptQueue,
    Option<&'static ImportedConversation>,
    Option<&'static AgentConversationTitle>,
    Has<vmux_session::TranscriptLoading>,
);

fn sync_views(
    mut pending: Query<
        (
            Entity,
            &mut ChatTranscriptProjection,
            &mut ChatSnapshotProjection,
            &ChatAttachmentProjection,
        ),
        ReadyViewFilter,
    >,
    world: ReadyWorld,
    bindings: Query<(Entity, &ChildOf, &EntityTarget<Session>), With<Binding>>,
    mut commands: Commands,
) {
    for (webview, mut transcript, mut snapshot, attachments) in &mut pending {
        let Some(session_entity) = world.targets.session(webview) else {
            continue;
        };
        let Some((mut projection, viewport)) = world.project(webview, session_entity) else {
            continue;
        };
        let already_bound = bindings.iter().any(|(_, parent, target)| {
            parent.parent() == webview
                && vmux_ecs::EntityTargetOps(*target).entity() == session_entity
        });
        if already_bound {
            crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
                .merge_tail(projection.transcript);
        } else {
            crate::host::session::ChatTranscriptProjectionMut(&mut transcript)
                .replace_tail(projection.transcript);
        }
        crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydrate_transcript(&mut transcript.state);
        crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydrate_snapshot(&mut projection.snapshot);
        snapshot.0 = projection.snapshot;
        let session = world
            .session_ids
            .get(session_entity)
            .map(|id| id.0.clone())
            .unwrap_or_default();
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &crate::state::ChatUiStatePatch {
                    viewport: Some(ChatViewportState {
                        session,
                        position: viewport,
                    }),
                    ..Default::default()
                },
            ),
        );
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &snapshot.0),
        );
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &transcript.state,
            ),
        );
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &crate::host::media::hydration::ChatAttachmentProjectionOps(attachments).state(),
            ),
        );
        let paths = crate::host::media::hydration::ChatAttachmentProjectionOps(attachments)
            .hydration_paths(&transcript.state, &snapshot.0);
        if !paths.is_empty() {
            commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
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
}

fn reset_synced(
    trigger: On<UiInput<vmux_ecs::page::PageReady>>,
    chat_views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if chat_views.get(webview).is_ok() {
        commands.entity(webview).remove::<ChatSynced>();
    }
}
