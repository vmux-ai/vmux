use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::json::JsonValue;
use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
use vmux_api::session::{EventId, Message as SessionMessage};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use super::TranscriptPage;
use super::group::{ChatMessages, TailWithPrompt};
use super::presentation::ChatPresentation;
#[cfg(test)]
use crate::event::ChatItem;
use crate::event::{
    CHAT_INITIAL_ITEM_LIMIT, ChatHistoryMoreRequest, ChatSnapshot, ChatViewport,
    ChatViewportChanged, PendingApproval, QueuedPromptSnapshot,
};
#[cfg(test)]
use crate::host::ChatTranscriptProjection;
use crate::host::{
    ChatSynced, HandoffEvent, ImportedConversation, PendingAgentChoice, SessionView, TranscriptTail,
};
use vmux_contract::team::Profile;
#[cfg(test)]
use vmux_ecs::EntityTarget;
use vmux_ecs::PageMetadata;
use vmux_ecs::time::DeadlinePlugin;
#[cfg(test)]
use vmux_ecs::time::{Clock, Deadline};
#[cfg(test)]
use vmux_session::SessionId;
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, Route, RunState, Session,
};
use vmux_transport::ServiceMessageSet;

use history::HistoryPlugin;
#[cfg(test)]
pub(crate) use ready::MergedTranscriptTail;
use ready::ReadyPlugin;

mod context;
mod history;
mod publish;
mod push;
mod ready;
#[cfg(test)]
mod tests;

pub(super) struct TranscriptPlugin;

impl Plugin for TranscriptPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, super::session::ChatSnapshotProjection>()
            .register_required_components::<SessionView, super::session::ChatTranscriptProjection>()
            .add_plugins((
                DeadlinePlugin::<StreamFlush>::default(),
                UiIpcEventPlugin::<(
                    ChatHistoryMoreRequest,
                    ChatViewportChanged,
                    crate::event::ChatToolFileOpen,
                )>::default(),
                ReadyPlugin,
                HistoryPlugin,
                publish::PublishPlugin,
                push::PushPlugin,
            ))
            .add_observer(despawn_bindings)
            .add_observer(despawn_handoffs)
            .add_observer(open_file)
            .configure_sets(
                Update,
                (PushSet, ReadySet, HistorySet)
                    .chain()
                    .after(ServiceMessageSet)
                    .after(vmux_ecs::PageOpenSet::HandleKnownPages)
                    .after(vmux_ecs::SessionSet::TranscriptReady)
                    .after(vmux_ecs::SessionSet::HistoryReady),
            )
            .add_systems(
                Update,
                (track_turn_duration, reset_navigated, attach, ApplyDeferred)
                    .chain()
                    .in_set(PreparePushSet)
                    .in_set(PushSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PreparePushSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PushSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ReadySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct HistorySet;

#[derive(Default)]
pub(super) struct StreamFlush;

#[derive(Component, Default)]
pub(super) struct PushState {
    pub(super) context: [bool; 7],
    pub(super) last: Option<Instant>,
    pub(super) pending: bool,
    pub(super) transcript_dirty: bool,
    pub(super) loading_dirty: bool,
}

impl PushState {
    pub(super) const STREAM_INTERVAL: Duration = Duration::from_millis(50);
}

#[derive(Clone, Copy)]
pub(super) struct PushSchedule {
    pub(super) streaming: bool,
    pub(super) urgent: bool,
    pub(super) elapsed: Option<Duration>,
}

impl From<PushSchedule> for bool {
    fn from(schedule: PushSchedule) -> Self {
        schedule.urgent
            || !schedule.streaming
            || schedule
                .elapsed
                .is_none_or(|elapsed| elapsed >= PushState::STREAM_INTERVAL)
    }
}

#[derive(Component)]
pub(super) struct Binding;

fn attach(
    sessions: Populated<Entity, (With<Session>, Without<PushState>)>,
    mut commands: Commands,
) {
    for session in &sessions {
        commands.entity(session).insert(PushState::default());
    }
}

fn despawn_bindings(
    removed: On<Remove<SessionView>>,
    bindings: Query<(Entity, &ChildOf), With<Binding>>,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &bindings {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
    }
}

fn despawn_handoffs(
    removed: On<Remove<ImportedConversation>>,
    handoffs: Query<(Entity, &ChildOf), With<HandoffEvent>>,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &handoffs {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
    }
}

fn open_file(
    event: On<UiEvent<crate::event::ChatToolFileOpen>>,
    views: Query<&PageMetadata, With<SessionView>>,
    mut commands: Commands,
) {
    let request = &event.payload;
    let Ok(metadata) = views.get(event.page) else {
        return;
    };
    if !matches!(
        Route::try_from(metadata.url.as_str()).ok(),
        Some(Route::Session(_))
    ) {
        return;
    }
    let Ok(url) = url::Url::parse(&request.url) else {
        return;
    };
    if url.to_file_path().is_err() {
        return;
    }
    let target = match request.open {
        Some(target) if target != OpenTarget::InPlace => target,
        _ if request.width.is_finite() && request.width >= 1280.0 => OpenTarget::InPane {
            direction: PaneDirection::Right,
            target: PaneTarget::Existing,
            mode: PaneOpenMode::NewStack,
        },
        _ => OpenTarget::InNewStack,
    };
    commands.trigger(UiEvent {
        page: event.page,
        payload: OpenRequest {
            value: request.url.clone(),
            open: Some(target),
        },
    });
}

pub(super) struct ChatProjection {
    pub(super) snapshot: ChatSnapshot,
    pub(super) transcript: TranscriptTail,
}

fn track_turn_duration(
    real_time: Option<Res<Time<bevy_time::Real>>>,
    virtual_time: Option<Res<Time>>,
    mut sessions: Populated<(&RunState, &mut AgentTurnMeta), Changed<RunState>>,
) {
    let now = real_time
        .as_deref()
        .map(Time::elapsed)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed))
        .unwrap_or_default();
    for (state, mut meta) in &mut sessions {
        match state {
            RunState::Streaming => {
                if meta.turn_start.is_none() {
                    meta.turn_start = Some(now);
                }
            }
            RunState::Idle | RunState::Errored => {
                if let Some(start) = meta.turn_start.take() {
                    meta.durations
                        .push(now.saturating_sub(start).as_secs() as u32);
                }
            }
            RunState::AwaitingApproval => {}
        }
    }
}

pub(super) struct ChatProjectionInput<'a> {
    pub(super) agent_id: &'a AgentId,
    pub(super) messages: &'a [SessionMessage],
    pub(super) message_times: &'a [u64],
    pub(super) state: &'a RunState,
    pub(super) run_approval: Option<&'a crate::RunApproval>,
    pub(super) run_error: Option<&'a crate::RunError>,
    pub(super) turn_meta: Option<&'a AgentTurnMeta>,
    pub(super) profile: Option<&'a Profile>,
    pub(super) user_profile: Option<&'a Profile>,
    pub(super) meta: Option<&'a PageMetadata>,
    pub(super) queue: &'a PromptQueue,
    pub(super) queued: Vec<QueuedPromptSnapshot>,
    pub(super) imported: Option<&'a ImportedConversation>,
    pub(super) imported_messages: &'a [SessionMessage],
    pub(super) conversation_title: Option<&'a AgentConversationTitle>,
    pub(super) fallback_title: &'a str,
    pub(super) transcript_loading: bool,
    pub(super) choice: Option<&'a PendingAgentChoice>,
    pub(super) viewport: Option<&'a ChatViewport>,
    pub(super) event_ids: &'a [EventId],
}

impl From<ChatProjectionInput<'_>> for ChatProjection {
    fn from(input: ChatProjectionInput<'_>) -> Self {
        let ChatProjectionInput {
            agent_id,
            messages,
            message_times,
            state,
            run_approval,
            run_error,
            turn_meta,
            profile,
            user_profile,
            meta,
            queue,
            queued,
            imported,
            imported_messages,
            conversation_title,
            fallback_title,
            transcript_loading,
            choice,
            viewport,
            event_ids,
        } = input;
        let durations = turn_meta.map_or(&[][..], |m| m.durations.as_slice());
        let messages = ChatMessages {
            imported: imported_messages,
            live: messages,
            message_times,
            durations,
            running: matches!(state, RunState::Streaming | RunState::AwaitingApproval),
            event_ids,
        };
        let min = CHAT_INITIAL_ITEM_LIMIT as usize;
        let limit = match viewport {
            Some(v) if !v.following => usize::from(&messages)
                .saturating_sub(v.loaded_start as usize)
                .max(min),
            _ => min,
        };
        let page = TranscriptPage::from(TailWithPrompt {
            messages: &messages,
            limit,
        });
        let user = user_profile.cloned().unwrap_or_default();
        let mut snapshot = ChatSnapshot {
            status: state.as_ref().to_string(),
            error: match (state, run_error) {
                (RunState::Errored, Some(e)) => e.0.clone(),
                _ => String::new(),
            },
            approval: match (state, run_approval) {
                (RunState::AwaitingApproval, Some(p)) => Some(PendingApproval::from((
                    p.call_id.clone(),
                    p.name.clone(),
                    &JsonValue::from(p.args.clone()),
                ))),
                _ => None,
            },
            agent_id: agent_id.0.clone(),
            agent_name: profile.map_or_else(String::new, |p| p.name.clone()),
            conversation_title: conversation_title
                .map(|t| t.0.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| fallback_title.to_string()),
            transcript_loading,
            agent_icon: meta.map_or_else(String::new, |m| m.icon.as_ref().to_string()),
            accent_color: profile.map_or_else(String::new, |p| p.avatar.color.clone()),
            user_name: user.name,
            user_initials: user.avatar.initials,
            user_color: user.avatar.color,
            handoff_source: imported.map_or_else(String::new, |i| i.source_agent.clone()),
            handoff_truncated: imported.is_some_and(|i| i.truncated),
            handoff_message_count: imported.map_or(0, |_| {
                u32::try_from(usize::from(&ChatMessages {
                    imported: imported_messages,
                    ..ChatMessages::default()
                }))
                .unwrap_or(u32::MAX)
            }),
            choice_question: choice.map_or_else(String::new, |c| c.question.clone()),
            choice_options: choice.map_or_else(Vec::new, |c| c.options.clone()),
            queued,
            paused: queue.paused,
            ..Default::default()
        };
        let () = ChatPresentation {
            snapshot: &mut snapshot,
            transcript_empty: page.items.is_empty(),
        }
        .into();
        Self {
            snapshot,
            transcript: TranscriptTail {
                items: page.items,
                start: page.start,
                total: page.total,
            },
        }
    }
}

fn reset_navigated(
    views: Populated<Entity, (With<SessionView>, With<ChatSynced>, Changed<PageMetadata>)>,
    mut commands: Commands,
) {
    for view in &views {
        commands.entity(view).remove::<ChatSynced>();
    }
}
