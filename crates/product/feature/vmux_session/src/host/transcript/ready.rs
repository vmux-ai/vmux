use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::team::{Profile, User};
use vmux_ecs::{EntityTarget, PageMetadata, UiStateWrite};
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, QueuedPromptReads, RunState,
    Session, SessionId, Transcripts,
};

use super::push::PushWorld;
use super::{Binding, ChatProjection, ReadySet};
use crate::event::{ChatAttachments, ChatViewport, ChatViewportState};
use crate::host::media::hydration::AttachmentHydrator;
use crate::host::{
    ChatAttachmentHydrationRequest, ChatSnapshotProjection, ChatSynced, ChatTranscriptProjection,
    HandoffEvent, ImportedConversation, PendingAgentChoice, SessionHandoffMessages, SessionView,
    TranscriptTail,
};
use crate::state::{ChatUiState, ChatUiStatePatch};

#[derive(SystemParam)]
pub(crate) struct TranscriptTailMerger<'w, 's> {
    pub(crate) transcripts: Query<'w, 's, &'static mut ChatTranscriptProjection>,
    pub(crate) snapshots: Query<'w, 's, &'static mut ChatSnapshotProjection>,
}

impl TranscriptTailMerger<'_, '_> {
    pub(crate) fn replace(transcript: &mut ChatTranscriptProjection, tail: TranscriptTail) -> bool {
        transcript.tail.clone_from(&tail.items);
        transcript.tail_start = tail.start;
        transcript.state.generation = transcript.state.generation.wrapping_add(1).max(1);
        transcript.state.request_id = 0;
        transcript.state.prepend_revision = 0;
        transcript.state.items = tail.items;
        transcript.state.loaded_start = tail.start;
        transcript.state.total = tail.total;
        transcript.state.loading = false;
        transcript.state.has_older = tail.start > 0;
        let (subagents, tasks) = <(u32, u32)>::from(crate::host::projection::ChatActivityCounts(
            &transcript.state.items,
        ));
        transcript.state.active_subagents = subagents;
        transcript.state.active_tasks = tasks;
        true
    }

    pub(crate) fn merge(transcript: &mut ChatTranscriptProjection, tail: TranscriptTail) -> bool {
        if transcript.state.generation != 0
            && transcript.tail_start == tail.start
            && transcript.tail == tail.items
            && transcript.state.total == tail.total
        {
            return false;
        }
        let initialized = transcript.state.generation != 0;
        if initialized && tail.total > transcript.state.total {
            let mut positions = std::collections::HashMap::new();
            for (position, item) in transcript.state.items.iter().enumerate() {
                for id in item.identity_keys() {
                    positions.entry(id).or_insert(position as u32);
                }
            }
            let mut shift = None;
            for (position, item) in tail.items.iter().enumerate() {
                for id in item.identity_keys() {
                    if let Some(previous) = positions.get(&id) {
                        let old = transcript.state.loaded_start.saturating_add(*previous);
                        let new = tail.start.saturating_add(position as u32);
                        if new > old && new - old <= tail.total - transcript.state.total {
                            shift = Some(new - old);
                        }
                        break;
                    }
                }
                if shift.is_some() {
                    break;
                }
            }
            if let Some(shift) = shift {
                transcript.state.loaded_start = transcript.state.loaded_start.saturating_add(shift);
                transcript.state.request_id = transcript.state.request_id.wrapping_add(1);
                transcript.state.loading = false;
            }
        }
        let compatible = initialized
            && tail.total >= transcript.state.total
            && transcript.state.loaded_start <= tail.start
            && tail.start.saturating_sub(transcript.state.loaded_start) as usize
                <= transcript.state.items.len();
        transcript.tail.clone_from(&tail.items);
        transcript.tail_start = tail.start;
        if compatible {
            let keep = tail.start.saturating_sub(transcript.state.loaded_start) as usize;
            transcript.state.items.truncate(keep);
            transcript.state.items.extend(tail.items);
        } else {
            transcript.state.generation = transcript.state.generation.wrapping_add(1).max(1);
            transcript.state.request_id = 0;
            transcript.state.prepend_revision = 0;
            transcript.state.items = tail.items;
            transcript.state.loaded_start = tail.start;
            transcript.state.loading = false;
        }
        transcript.state.total = tail.total;
        if transcript.state.loaded_start > 0 {
            transcript.state.has_older = true;
        }
        if transcript.state.loaded_start == 0 {
            transcript.state.loading = false;
        }
        let (subagents, tasks) = <(u32, u32)>::from(crate::host::projection::ChatActivityCounts(
            &transcript.state.items,
        ));
        transcript.state.active_subagents = subagents;
        transcript.state.active_tasks = tasks;
        true
    }
}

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
                    position: self.viewports.get(session).ok().copied(),
                }),
                ..Default::default()
            };
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(webview, &patch));
        }
        commands.trigger(UiStateWrite::<ChatUiState>::from_event(
            webview,
            &snapshot.0,
        ));
        if transcript_changed {
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(
                webview,
                &transcript.state,
            ));
        }
        if let Some(paths) = attachments
            .map(|a| AttachmentHydrator::hydration_paths(a, &transcript.state, &snapshot.0))
            .filter(|paths| !paths.is_empty())
        {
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
    handoffs: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static vmux_ecs::Order,
            &'static crate::MessageContent,
        ),
        With<HandoffEvent>,
    >,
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
        let imported_messages =
            SessionHandoffMessages::from((session_entity, self.handoffs.iter())).0;
        let mut projection = self.transcripts.read(session_entity, |conversation| {
            ChatProjection::from(super::ChatProjectionInput {
                agent_id,
                messages: &conversation.messages,
                message_times: &conversation.created_at,
                state,
                run_approval: approval,
                run_error: error,
                turn_meta,
                profile,
                user_profile,
                meta,
                queue,
                queued: self.queued.snapshot(session_entity),
                imported,
                imported_messages: &imported_messages,
                conversation_title: title,
                fallback_title: name.as_str(),
                transcript_loading,
                choice,
                viewport: viewport.as_ref(),
                event_ids: &conversation.event_ids,
            })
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
    pending: Query<Entity, ReadyViewFilter>,
    mut merger: TranscriptTailMerger,
    mut hydrator: AttachmentHydrator,
    world: ReadyWorld,
    bindings: Query<(Entity, &ChildOf, &EntityTarget<Session>), With<Binding>>,
) {
    for webview in &pending {
        let Ok(mut transcript) = merger.transcripts.get_mut(webview) else {
            continue;
        };
        let Ok(mut snapshot) = merger.snapshots.get_mut(webview) else {
            continue;
        };
        let attachments = hydrator.attachments.get(webview).ok();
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
            TranscriptTailMerger::merge(&mut transcript, projection.transcript);
        } else {
            TranscriptTailMerger::replace(&mut transcript, projection.transcript);
        }
        if let Some(attachments) = attachments {
            AttachmentHydrator::hydrate_transcript(attachments, &mut transcript.state);
            AttachmentHydrator::hydrate_snapshot(attachments, &mut projection.snapshot);
        }
        snapshot.0 = projection.snapshot;
        let session = world
            .session_ids
            .get(session_entity)
            .map(|id| id.0.clone())
            .unwrap_or_default();
        hydrator
            .commands
            .trigger(UiStateWrite::<ChatUiState>::from_event(
                webview,
                &ChatUiStatePatch {
                    viewport: Some(ChatViewportState {
                        session,
                        position: viewport,
                    }),
                    ..Default::default()
                },
            ));
        hydrator
            .commands
            .trigger(UiStateWrite::<ChatUiState>::from_event(
                webview,
                &snapshot.0,
            ));
        hydrator
            .commands
            .trigger(UiStateWrite::<ChatUiState>::from_event(
                webview,
                &transcript.state,
            ));
        hydrator
            .commands
            .trigger(UiStateWrite::<ChatUiState>::from_event(
                webview,
                &ChatAttachments {
                    attachments: attachments.map(|a| a.selected.clone()).unwrap_or_default(),
                },
            ));
        if let Some(attachments) = attachments {
            let paths =
                AttachmentHydrator::hydration_paths(attachments, &transcript.state, &snapshot.0);
            if !paths.is_empty() {
                hydrator
                    .commands
                    .trigger(ChatAttachmentHydrationRequest { webview, paths });
            }
        }
        hydrator.commands.entity(webview).insert(ChatSynced);
        if !already_bound {
            for (binding, parent, _) in &bindings {
                if parent.parent() == webview {
                    hydrator.commands.entity(binding).despawn();
                }
            }
            hydrator.commands.spawn((
                EntityTarget::<Session>::new(session_entity),
                ChildOf(webview),
                Binding,
            ));
        }
    }
}

fn reset_synced(
    trigger: On<vmux_ecs::UiPageReady>,
    chat_views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if chat_views.get(webview).is_ok() {
        commands.entity(webview).remove::<ChatSynced>();
    }
}
