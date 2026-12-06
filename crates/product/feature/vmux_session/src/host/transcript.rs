use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};

use super::group::ChatMessages;
use super::presentation::ChatPresentation;
#[cfg(test)]
use crate::event::ChatItem;
use crate::event::{
    CHAT_INITIAL_ITEM_LIMIT, ChatHistoryMoreRequest, ChatSnapshot, ChatViewport,
    ChatViewportChanged, PendingApproval, QueuedPromptSnapshot,
};
#[cfg(test)]
use crate::host::{ChatHistoryResult, ChatTranscriptProjection};
use crate::host::{
    ChatSynced, HandoffEvent, ImportedConversation, PendingAgentChoice, SessionView, TranscriptTail,
};
use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
#[cfg(test)]
use vmux_ecs::EntityTarget;
use vmux_ecs::PageMetadata;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::team::Profile;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
#[cfg(test)]
use vmux_session::SessionId;
use vmux_session::{
    AgentConversationTitle, AgentId, AgentTurnMeta, PromptQueue, QueuedPromptReads, Route,
    RunState, Session,
};

use history::HistoryPlugin;
use push::PushWorld;
use ready::ReadyPlugin;

mod collect;
mod context;
mod history;
mod publish;
mod push;
mod ready;
#[cfg(test)]
mod tests;

pub(super) struct TranscriptPlugin;

impl bevy::prelude::Plugin for TranscriptPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<DeadlinePlugin<StreamFlush>>() {
            app.add_plugins(DeadlinePlugin::<StreamFlush>::default());
        }
        app.add_plugins((
            UiEventPlugin::<(
                ChatHistoryMoreRequest,
                ChatViewportChanged,
                crate::event::ChatToolFileOpen,
            )>::default(),
            ReadyPlugin,
            HistoryPlugin,
        ))
        .add_observer(open_file)
        .add_observer(unbind)
        .add_observer(retire_handoff_events)
        .configure_sets(
            Update,
            (PushSet, ReadySet, HistorySet)
                .chain()
                .after(ServiceMessageSet)
                .after(vmux_ecs::PageOpenSet::HandleKnownPages)
                .after(vmux_session::TranscriptReadySet)
                .after(vmux_session::history::Ready),
        )
        .add_systems(
            Update,
            (
                track_turn_duration,
                reset_navigated,
                attach,
                bevy::ecs::schedule::ApplyDeferred,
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
struct StreamFlush;

#[derive(Component, Default)]
pub(super) struct PushState {
    pub(super) context: [bool; 7],
    pub(super) last: Option<std::time::Instant>,
    pub(super) pending: bool,
}

impl PushState {
    const STREAM_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

    fn due(streaming: bool, urgent: bool, elapsed: Option<std::time::Duration>) -> bool {
        urgent || !streaming || elapsed.is_none_or(|elapsed| elapsed >= Self::STREAM_INTERVAL)
    }
}

#[derive(Component)]
pub(super) struct Binding;

fn attach(sessions: Query<Entity, (With<Session>, Without<PushState>)>, mut commands: Commands) {
    for session in &sessions {
        commands.entity(session).insert(PushState::default());
    }
}

fn unbind(
    event: On<Remove<SessionView>>,
    bindings: Query<(Entity, &ChildOf), With<Binding>>,
    mut commands: Commands,
) {
    for (binding, parent) in &bindings {
        if parent.parent() == event.entity {
            commands.entity(binding).despawn();
        }
    }
}

fn retire_handoff_events(
    event: On<Remove<ImportedConversation>>,
    handoffs: Query<(Entity, &ChildOf), With<HandoffEvent>>,
    mut commands: Commands,
) {
    for (entity, parent) in &handoffs {
        if parent.parent() == event.entity {
            commands.entity(entity).despawn();
        }
    }
}

fn open_file(
    event: On<UiInput<crate::event::ChatToolFileOpen>>,
    views: Query<&PageMetadata, With<SessionView>>,
    mut commands: Commands,
) {
    let request = &event.payload;
    let Ok(metadata) = views.get(event.webview) else {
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
    commands.trigger(UiInput {
        webview: event.webview,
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

impl PushWorld<'_, '_> {
    #[allow(clippy::type_complexity)]
    pub(super) fn prepare_session_update(
        &self,
        item: (
            Entity,
            Ref<'_, AgentId>,
            Ref<'_, Name>,
            Ref<'_, RunState>,
            Option<Ref<'_, AgentTurnMeta>>,
            Option<Ref<'_, Profile>>,
            Ref<'_, PromptQueue>,
            Option<Ref<'_, ImportedConversation>>,
            Option<Ref<'_, AgentConversationTitle>>,
            bool,
            Option<Ref<'_, Children>>,
        ),
        user_profile: Option<&Profile>,
        user_moved: bool,
        pushes: &mut Query<&mut PushState>,
        changed_transcripts: &std::collections::HashSet<Entity>,
        loading_changes: &std::collections::HashSet<Entity>,
    ) -> Option<(
        Entity,
        Entity,
        Option<bool>,
        Option<ChatProjection>,
        bool,
        [bool; 7],
        std::time::Instant,
    )> {
        let (
            session,
            agent_id,
            name,
            state,
            turn_meta,
            profile,
            queue,
            imported,
            title,
            loading,
            children,
        ) = item;
        let Ok(mut push) = pushes.get_mut(session) else {
            return None;
        };
        let conversation_changed = children
            .as_ref()
            .is_some_and(|children| children.is_changed())
            || changed_transcripts.contains(&session);
        let context_changed = Self::context_changed(
            user_moved,
            loading_changes.contains(&session) || self.run_details_changed(session),
            &agent_id,
            &name,
            &state,
            turn_meta.as_ref(),
            profile.as_ref(),
            imported.as_ref(),
            title.as_ref(),
        );
        let moved = context_changed || queue.is_changed();
        if !moved && !conversation_changed && !push.pending {
            return None;
        }
        let Some((webview, meta)) = self.find_view(session) else {
            push.pending = true;
            return None;
        };
        let now = std::time::Instant::now();
        let choice = self.choices.get(webview).ok();
        let context = Self::session_context(
            turn_meta.as_ref(),
            profile.as_ref(),
            imported.as_ref(),
            title.as_ref(),
            user_profile,
            meta.as_ref(),
            choice.as_ref(),
        );
        let initialized = self.has_binding(webview, session);
        if let Some(update) = self.queue_only_update(
            session,
            webview,
            &queue,
            initialized,
            context_changed,
            conversation_changed,
            &push,
            context,
            meta.as_ref(),
            choice.as_ref(),
            now,
        ) {
            return Some(update);
        }
        let elapsed = push.last.map(|last| now.saturating_duration_since(last));
        if !PushState::due(matches!(*state, RunState::Streaming), moved, elapsed) {
            push.pending = true;
            return None;
        }
        push.pending = false;
        let projection = self.project_session(
            session,
            &agent_id,
            &name,
            &state,
            turn_meta.as_deref(),
            profile.as_deref(),
            user_profile,
            meta.as_deref(),
            &queue,
            imported.as_deref(),
            title.as_deref(),
            loading,
            choice.as_deref(),
            initialized,
        );
        Some((
            session,
            webview,
            None,
            Some(projection),
            initialized,
            context,
            now,
        ))
    }
}

fn track_turn_duration(
    time: Res<Time>,
    mut sessions: Query<(&RunState, &mut AgentTurnMeta), Changed<RunState>>,
) {
    for (state, mut meta) in &mut sessions {
        match state {
            RunState::Streaming => {
                if meta.turn_start.is_none() {
                    meta.turn_start = Some(time.elapsed());
                }
            }
            RunState::Idle | RunState::Errored => {
                if let Some(start) = meta.turn_start.take() {
                    meta.durations
                        .push(time.elapsed().saturating_sub(start).as_secs() as u32);
                }
            }
            RunState::AwaitingApproval => {}
        }
    }
}

fn push_to_page(
    mut world: PushWorld,
    mut pushes: Query<&mut PushState>,
    deadlines: Query<(), With<Deadline<StreamFlush>>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let (changed_transcripts, mut loading_changes) = world.changed_sessions();
    for session in world.loading_finished.read() {
        loading_changes.insert(session);
    }
    for session in world.setup_finished.read() {
        loading_changes.insert(session);
    }
    let updates = world.collect_updates(&mut pushes, &changed_transcripts, &loading_changes);
    world.publish_updates(updates, &mut pushes, &mut commands);
    let now = std::time::Instant::now();
    for (session, _, _, _, _, _, _, _, _, _, _) in &world.sessions {
        let Ok(push) = pushes.get(session) else {
            continue;
        };
        if push.pending && world.find_view(session).is_some() {
            if let Some(clock) = clock.as_deref()
                && !deadlines.contains(session)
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
        } else if deadlines.contains(session) {
            commands.entity(session).remove::<Deadline<StreamFlush>>();
        }
    }
}

impl QueuedPromptReads<'_, '_> {
    pub(super) fn snapshot(&self, session: Entity) -> Vec<QueuedPromptSnapshot> {
        let mut queued = Vec::new();
        for (id, text, media) in self.visible(session) {
            let mut attachments = Vec::with_capacity(media.len());
            for attachment in media {
                attachments.push(crate::event::ChatAttachment {
                    path: attachment.path.clone(),
                    name: attachment.name.clone(),
                    mime_type: attachment.mime_type.clone(),
                    size: attachment.size,
                    ..Default::default()
                });
            }
            queued.push(QueuedPromptSnapshot {
                id,
                text: text.to_string(),
                attachments,
            });
        }
        queued
    }
}

impl ChatProjection {
    pub(super) fn prepare(&mut self, preparation: &crate::Preparation) {
        if !preparation.active() {
            return;
        }
        self.snapshot.status = if preparation.phase == crate::PreparationPhase::Installing {
            "installing"
        } else {
            "preparing"
        }
        .into();
        self.snapshot.error = preparation.detail.clone();
        self.snapshot.install_percent = preparation.percent;
    }

    pub(super) fn authenticate(&mut self, authentication: &crate::Authentication) {
        if !authentication.active {
            return;
        }
        self.snapshot.status = "authentication".into();
        self.snapshot.authentication_methods = authentication.methods.clone();
        self.snapshot.authentication_pending = authentication.pending;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        agent_id: &AgentId,
        messages: &[vmux_api::session::Message],
        message_times: &[u64],
        state: &RunState,
        run_approval: Option<&crate::RunApproval>,
        run_error: Option<&crate::RunError>,
        turn_meta: Option<&AgentTurnMeta>,
        profile: Option<&Profile>,
        user_profile: Option<&Profile>,
        meta: Option<&PageMetadata>,
        queue: &PromptQueue,
        queued: Vec<QueuedPromptSnapshot>,
        imported: Option<&ImportedConversation>,
        imported_messages: &[vmux_api::session::Message],
        conversation_title: Option<&AgentConversationTitle>,
        fallback_title: &str,
        transcript_loading: bool,
        choice: Option<&PendingAgentChoice>,
        viewport: Option<&ChatViewport>,
        event_ids: &[vmux_api::session::EventId],
    ) -> Self {
        let durations: &[u32] = turn_meta.map(|m| m.durations.as_slice()).unwrap_or(&[]);
        let running = matches!(state, RunState::Streaming | RunState::AwaitingApproval);
        let messages = ChatMessages::new(
            imported_messages,
            messages,
            message_times,
            durations,
            running,
        )
        .with_event_ids(event_ids);
        let limit = viewport.map_or(CHAT_INITIAL_ITEM_LIMIT as usize, |viewport| {
            viewport.item_limit(messages.item_count())
        });
        let page = messages.tail_with_prompt(limit);
        let error = if matches!(state, RunState::Errored) {
            run_error.map(|error| error.0.clone()).unwrap_or_default()
        } else {
            String::new()
        };
        let approval = if matches!(state, RunState::AwaitingApproval) {
            run_approval.map(|pending| {
                let args = vmux_api::json::JsonValue::from(pending.args.clone());
                PendingApproval::new(pending.call_id.clone(), pending.name.clone(), &args)
            })
        } else {
            None
        };
        let (agent_name, accent_color) = profile.map_or_else(Default::default, |p| {
            (p.name.clone(), p.avatar.color.clone())
        });
        let default_user = Profile::user();
        let user = user_profile.unwrap_or(&default_user);
        let agent_icon = meta.map_or_else(String::new, |m| m.icon.favicon_url().to_string());
        let transcript_empty = page.items.is_empty();
        let handoff_message_count = imported.map_or(0, |_| {
            u32::try_from(ChatMessages::new(imported_messages, &[], &[], &[], false).item_count())
                .unwrap_or(u32::MAX)
        });
        let mut snapshot = ChatSnapshot {
            status: state.status().to_string(),
            error,
            approval,
            agent_id: agent_id.0.clone(),
            agent_name,
            conversation_title: conversation_title
                .map(|title| title.0.clone())
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| fallback_title.to_string()),
            transcript_loading,
            agent_icon,
            accent_color,
            user_name: user.name.clone(),
            user_initials: user.avatar.initials.clone(),
            user_color: user.avatar.color.clone(),
            handoff_source: imported.map_or_else(String::new, |i| i.source_agent.clone()),
            handoff_truncated: imported.is_some_and(|imported| imported.truncated),
            handoff_message_count,
            choice_question: choice.map_or_else(String::new, |c| c.question.clone()),
            choice_options: choice.map_or_else(Vec::new, |c| c.options.clone()),
            queued,
            paused: queue.paused,
            ..Default::default()
        };
        ChatPresentation::apply(&mut snapshot, transcript_empty);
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
    views: Query<Entity, (With<SessionView>, With<ChatSynced>, Changed<PageMetadata>)>,
    mut commands: Commands,
) {
    for view in &views {
        commands.entity(view).remove::<ChatSynced>();
    }
}
