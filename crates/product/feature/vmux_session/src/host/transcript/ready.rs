use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::team::Profile;
use vmux_ecs::{EntityTarget, PageMetadata, UiStateWrite};
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, RunState, Session, SessionId,
};

use super::context::{ConversationSources, ProjectionInputs, SessionRunDetails};
use super::{Binding, ChatProjection, ReadySet};
use crate::event::{ChatAttachments, ChatViewport, ChatViewportState};
use crate::host::media::hydration::AttachmentHydrator;
use crate::host::{
    ChatAttachmentHydrationRequest, ChatAttachmentProjection, ChatSnapshotProjection, ChatSynced,
    ChatTranscriptProjection, ImportedConversation, PendingAgentChoice, SessionView,
    TranscriptTail,
};
use crate::state::{ChatUiState, ChatUiStatePatch};

#[derive(SystemParam)]
pub(crate) struct TranscriptTailMerger<'w, 's> {
    pub(crate) transcripts: Query<'w, 's, &'static mut ChatTranscriptProjection>,
    pub(crate) snapshots: Query<'w, 's, &'static mut ChatSnapshotProjection>,
    pub(crate) attachments: Query<'w, 's, &'static ChatAttachmentProjection>,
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

type ReadyViewFilter = (
    With<SessionView>,
    With<vmux_ecs::page::PageReady>,
    Without<ChatSynced>,
);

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

#[derive(SystemParam)]
struct ReadyTargets<'w, 's> {
    views: super::super::session::SessionViews<'w, 's>,
    child_of: Query<'w, 's, &'static ChildOf>,
    metadata: Query<'w, 's, &'static PageMetadata>,
    sessions: Query<'w, 's, SessionProjection>,
    choices: Query<'w, 's, &'static PendingAgentChoice>,
    session_ids: Query<'w, 's, &'static SessionId, With<Session>>,
}

impl ReadyTargets<'_, '_> {
    fn project(
        &self,
        webview: Entity,
        session_entity: Entity,
        sources: &ConversationSources<'_, '_>,
        details: &SessionRunDetails<'_, '_>,
    ) -> Option<(ChatProjection, Option<ChatViewport>)> {
        let user_profile = sources.user_profiles.single().ok();
        let stack = self
            .child_of
            .get(webview)
            .map(ChildOf::parent)
            .unwrap_or(Entity::PLACEHOLDER);
        let (agent_id, name, state, turn_meta, profile, queue, imported, title, transcript_loading) =
            self.sessions.get(session_entity).ok()?;
        let meta = self.metadata.get(stack).ok();
        let choice = self.choices.get(webview).ok();
        Some(sources.project(
            details,
            ProjectionInputs {
                session: session_entity,
                agent_id,
                name,
                state,
                turn_meta,
                profile,
                user_profile: user_profile.as_deref(),
                meta,
                queue,
                imported,
                title,
                transcript_loading,
                choice,
                include_viewport: true,
            },
        ))
    }
}

fn sync_views(
    pending: Populated<Entity, ReadyViewFilter>,
    mut views: TranscriptTailMerger,
    details: SessionRunDetails,
    sources: ConversationSources,
    targets: ReadyTargets,
    bindings: Query<(Entity, &ChildOf, &EntityTarget<Session>), With<Binding>>,
    mut commands: Commands,
) {
    type Write = UiStateWrite<ChatUiState>;
    for webview in &pending {
        let (Ok(mut transcript), Ok(mut snapshot)) = (
            views.transcripts.get_mut(webview),
            views.snapshots.get_mut(webview),
        ) else {
            continue;
        };
        let attachments = views.attachments.get(webview).ok();
        let Some(session_entity) = targets.views.session(webview) else {
            continue;
        };
        let Some((mut projection, viewport)) =
            targets.project(webview, session_entity, &sources, &details)
        else {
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
        let session = targets
            .session_ids
            .get(session_entity)
            .map(|id| id.0.clone())
            .unwrap_or_default();
        let viewport_patch = ChatUiStatePatch {
            viewport: Some(ChatViewportState {
                session,
                position: viewport,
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
            let paths =
                AttachmentHydrator::hydration_paths(attachments, &transcript.state, &snapshot.0);
            if !paths.is_empty() {
                commands.trigger(ChatAttachmentHydrationRequest { webview, paths });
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
