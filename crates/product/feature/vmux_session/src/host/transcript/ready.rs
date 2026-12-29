use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;

use super::ReadySet;
use super::context::ProjectChatView;
use crate::host::{
    ChatSynced, ChatTranscriptProjection, PendingAgentChoice, SessionView, TranscriptTail,
};

#[derive(Clone, Copy)]
pub(crate) struct ReplacedTranscriptTail(pub(crate) bool);

impl From<(&mut ChatTranscriptProjection, TranscriptTail)> for ReplacedTranscriptTail {
    fn from((transcript, tail): (&mut ChatTranscriptProjection, TranscriptTail)) -> Self {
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
        Self(true)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MergedTranscriptTail(pub(crate) bool);

impl From<(&mut ChatTranscriptProjection, TranscriptTail)> for MergedTranscriptTail {
    fn from((transcript, tail): (&mut ChatTranscriptProjection, TranscriptTail)) -> Self {
        if transcript.state.generation != 0
            && transcript.tail_start == tail.start
            && transcript.tail == tail.items
            && transcript.state.total == tail.total
        {
            return Self(false);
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
        Self(true)
    }
}

pub(super) struct ReadyPlugin;

impl Plugin for ReadyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset_synced)
            .add_systems(Update, sync_views.in_set(ReadySet));
    }
}

fn sync_views(
    pending: Populated<
        Entity,
        (
            With<SessionView>,
            With<vmux_ecs::page::PageReady>,
            Without<ChatSynced>,
        ),
    >,
    views: super::super::session::SessionViews,
    child_of: Query<&ChildOf>,
    metadata: Query<&PageMetadata>,
    choices: Query<&PendingAgentChoice>,
    mut commands: Commands,
) {
    for webview in &pending {
        let Some(session_entity) = views.session(webview) else {
            continue;
        };
        let stack = child_of
            .get(webview)
            .map(ChildOf::parent)
            .unwrap_or(Entity::PLACEHOLDER);
        commands.trigger(ProjectChatView {
            webview,
            session: session_entity,
            meta: metadata.get(stack).ok().cloned(),
            choice: choices.get(webview).ok().cloned(),
            initialized: false,
            ready_sync: true,
            context: [false; 7],
            now: None,
        });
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
