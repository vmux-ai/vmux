use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_ecs::{DespawnChildrenOnRemovePlugin, UiEvent, UiIpcEventPlugin};

use super::group::ChatMessages;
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
use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
#[cfg(test)]
use vmux_ecs::EntityTarget;
use vmux_ecs::PageMetadata;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::team::Profile;
#[cfg(test)]
use vmux_ecs::time::Clock;
use vmux_ecs::time::{Deadline, DeadlinePlugin};
#[cfg(test)]
use vmux_session::SessionId;
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, Route, RunState, Session,
};

use context::{ConversationSources, SessionRunDetails};
use history::HistoryPlugin;
use publish::PushViews;
use push::{ChangedSession, PushPass, PushScheduleState, TranscriptChanges};
use ready::ReadyPlugin;
#[cfg(test)]
pub(crate) use ready::TranscriptTailMerger;

mod context;
mod history;
mod projection;
mod publish;
mod push;
mod ready;
#[cfg(test)]
mod tests;

pub(super) struct TranscriptPlugin;

impl bevy_app::prelude::Plugin for TranscriptPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, super::session::ChatSnapshotProjection>()
            .register_required_components::<SessionView, super::session::ChatTranscriptProjection>()
            .add_plugins((
                DeadlinePlugin::<StreamFlush>::default(),
                DespawnChildrenOnRemovePlugin::<SessionView, With<Binding>>::default(),
                DespawnChildrenOnRemovePlugin::<ImportedConversation, With<HandoffEvent>>::default(
                ),
                UiIpcEventPlugin::<(
                    ChatHistoryMoreRequest,
                    ChatViewportChanged,
                    crate::event::ChatToolFileOpen,
                )>::default(),
                ReadyPlugin,
                HistoryPlugin,
            ))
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
                (
                    track_turn_duration,
                    reset_navigated,
                    attach,
                    bevy_ecs::schedule::ApplyDeferred,
                    push_to_page,
                )
                    .chain()
                    .in_set(PushSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PushSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ReadySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct HistorySet;

#[derive(Default)]
pub(super) struct StreamFlush;

#[derive(Component, Default)]
pub(super) struct PushState {
    pub(super) context: [bool; 7],
    pub(super) last: Option<std::time::Instant>,
    pub(super) pending: bool,
}

impl PushState {
    pub(super) const STREAM_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);
}

#[derive(Clone, Copy)]
pub(super) struct PushSchedule {
    pub(super) streaming: bool,
    pub(super) urgent: bool,
    pub(super) elapsed: Option<std::time::Duration>,
}

impl PushSchedule {
    pub(super) fn new(streaming: bool, urgent: bool, elapsed: Option<std::time::Duration>) -> Self {
        Self {
            streaming,
            urgent,
            elapsed,
        }
    }

    pub(super) fn due(self) -> bool {
        self.urgent
            || !self.streaming
            || self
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

fn open_file(
    event: On<UiEvent<crate::event::ChatToolFileOpen>>,
    views: Query<&PageMetadata, With<SessionView>>,
    mut commands: Commands,
) {
    let request = &event.payload;
    let Ok(metadata) = views.get(event.page) else {
        return;
    };
    if !matches!(Route::parse(&metadata.url), Some(Route::Session(_))) {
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
        payload: vmux_api::command_bar::OpenRequest {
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

fn push_to_page(
    mut changes: TranscriptChanges,
    details: SessionRunDetails,
    sources: ConversationSources,
    mut views: PushViews,
    sessions: Query<ChangedSession>,
    mut schedule: PushScheduleState,
    mut commands: Commands,
) {
    let (changed_transcripts, loading_changes) = changes.drain();
    let now = schedule
        .clock
        .as_deref()
        .map_or_else(std::time::Instant::now, |clock| clock.now());
    let user_profile = sources.user_profiles.single().ok();
    let pass = PushPass {
        changed_transcripts: &changed_transcripts,
        loading_changes: &loading_changes,
        user_profile: user_profile.as_deref(),
        user_moved: user_profile
            .as_ref()
            .is_some_and(|profile| profile.is_changed()),
        now,
    };
    let mut updates = Vec::new();
    for item in &sessions {
        schedule.collect_session(&item, &pass, &details, &sources, &views, &mut updates);
    }
    for mut update in updates {
        let Ok(mut push) = schedule.pushes.get_mut(update.session) else {
            continue;
        };
        if let Some(paused) = update.queue_paused {
            let queued = sources.queued.snapshot(update.session);
            if views.publish_queue_only(update.webview, queued, paused, &mut commands) {
                push.last = Some(update.now);
            }
            continue;
        }
        if views.publish_full(&mut update, &mut commands) {
            push.context = update.context;
            push.last = Some(update.now);
        } else {
            push.pending = true;
        }
    }
    for row in &sessions {
        let session = row.0;
        let Ok(push) = schedule.pushes.get(session) else {
            continue;
        };
        if push.pending && !views.find_views(session).is_empty() {
            if let Some(clock) = schedule.clock.as_deref()
                && !schedule.deadlines.contains(session)
            {
                let elapsed = push
                    .last
                    .map(|last| now.saturating_duration_since(last))
                    .unwrap_or_default();
                let remaining = PushState::STREAM_INTERVAL
                    .saturating_sub(elapsed)
                    .max(std::time::Duration::from_millis(1));
                commands
                    .entity(session)
                    .insert(Deadline::<StreamFlush>::after(clock, remaining));
            }
        } else if schedule.deadlines.contains(session) {
            commands.entity(session).remove::<Deadline<StreamFlush>>();
        }
    }
}

pub(super) struct ChatProjectionInput<'a> {
    pub(super) agent_id: &'a AgentId,
    pub(super) messages: &'a [vmux_api::session::Message],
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
    pub(super) imported_messages: &'a [vmux_api::session::Message],
    pub(super) conversation_title: Option<&'a AgentConversationTitle>,
    pub(super) fallback_title: &'a str,
    pub(super) transcript_loading: bool,
    pub(super) choice: Option<&'a PendingAgentChoice>,
    pub(super) viewport: Option<&'a ChatViewport>,
    pub(super) event_ids: &'a [vmux_api::session::EventId],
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
        let messages = ChatMessages::new(
            imported_messages,
            messages,
            message_times,
            durations,
            matches!(state, RunState::Streaming | RunState::AwaitingApproval),
        )
        .with_event_ids(event_ids);
        let min = CHAT_INITIAL_ITEM_LIMIT as usize;
        let limit = match viewport {
            Some(v) if !v.following => messages
                .item_count()
                .saturating_sub(v.loaded_start as usize)
                .max(min),
            _ => min,
        };
        let page = messages.tail_with_prompt(limit);
        let user = user_profile.cloned().unwrap_or_else(Profile::user);
        let mut snapshot = ChatSnapshot {
            status: state.as_ref().to_string(),
            error: match (state, run_error) {
                (RunState::Errored, Some(e)) => e.0.clone(),
                _ => String::new(),
            },
            approval: match (state, run_approval) {
                (RunState::AwaitingApproval, Some(p)) => Some(PendingApproval::new(
                    p.call_id.clone(),
                    p.name.clone(),
                    &vmux_api::json::JsonValue::from(p.args.clone()),
                )),
                _ => None,
            },
            agent_id: agent_id.0.clone(),
            agent_name: profile.map_or_else(String::new, |p| p.name.clone()),
            conversation_title: conversation_title
                .map(|t| t.0.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| fallback_title.to_string()),
            transcript_loading,
            agent_icon: meta.map_or_else(String::new, |m| m.icon.favicon_url().to_string()),
            accent_color: profile.map_or_else(String::new, |p| p.avatar.color.clone()),
            user_name: user.name,
            user_initials: user.avatar.initials,
            user_color: user.avatar.color,
            handoff_source: imported.map_or_else(String::new, |i| i.source_agent.clone()),
            handoff_truncated: imported.is_some_and(|i| i.truncated),
            handoff_message_count: imported.map_or(0, |_| {
                u32::try_from(
                    ChatMessages::new(imported_messages, &[], &[], &[], false).item_count(),
                )
                .unwrap_or(u32::MAX)
            }),
            choice_question: choice.map_or_else(String::new, |c| c.question.clone()),
            choice_options: choice.map_or_else(Vec::new, |c| c.options.clone()),
            queued,
            paused: queue.paused,
            ..Default::default()
        };
        ChatPresentation::apply(&mut snapshot, page.items.is_empty());
        Self {
            snapshot,
            transcript: TranscriptTail {
                items: page.items,
                start: u32::try_from(page.start).unwrap_or(u32::MAX),
                total: u32::try_from(page.total).unwrap_or(u32::MAX),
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
