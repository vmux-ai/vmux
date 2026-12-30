use std::mem;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::team::{Profile, User};
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{CreatedAt, EntityTarget, EntityTargetOps, PageMetadata, UiIpcBlocked};
use vmux_session::{ConversationEvent, EventIdentity, MessageContent, RunState, Session};

use super::context::{ProjectChatView, SessionProjectRow};
use super::publish::PublishQueueOnly;
use super::{Binding, PreparePushSet, PushSchedule, PushSet, PushState, StreamFlush};
use crate::host::{ChatSynced, HandoffEvent, PendingAgentChoice, SessionView};

pub(super) struct PushPlugin;

impl Plugin for PushPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                detect_changes,
                emit,
                bevy_ecs::schedule::ApplyDeferred,
                schedule_flush,
            )
                .chain()
                .after(PreparePushSet)
                .in_set(PushSet),
        );
    }
}

fn detect_changes(
    changed_events: Query<
        &ChildOf,
        (
            With<ConversationEvent>,
            Or<(
                Added<ConversationEvent>,
                Changed<EventIdentity>,
                Changed<MessageContent>,
                Changed<CreatedAt>,
                Changed<vmux_ecs::Order>,
            )>,
        ),
    >,
    changed_handoffs: Query<
        &ChildOf,
        (
            With<HandoffEvent>,
            Or<(
                Added<HandoffEvent>,
                Changed<MessageContent>,
                Changed<vmux_ecs::Order>,
            )>,
        ),
    >,
    loading_started: Query<Entity, Added<vmux_ecs::Loading>>,
    mut loading_finished: RemovedComponents<vmux_ecs::Loading>,
    setup_started: Query<Entity, Added<vmux_session::SetupPending>>,
    mut setup_finished: RemovedComponents<vmux_session::SetupPending>,
    mut pushes: Query<&mut PushState>,
) {
    for parent in &changed_events {
        if let Ok(mut push) = pushes.get_mut(parent.parent()) {
            push.transcript_dirty = true;
        }
    }
    for parent in &changed_handoffs {
        if let Ok(mut push) = pushes.get_mut(parent.parent()) {
            push.transcript_dirty = true;
        }
    }
    for session in loading_started
        .iter()
        .chain(loading_finished.read())
        .chain(setup_started.iter())
        .chain(setup_finished.read())
    {
        if let Ok(mut push) = pushes.get_mut(session) {
            push.loading_dirty = true;
        }
    }
}

fn emit(
    mut sessions: Query<(SessionProjectRow, &mut PushState)>,
    stacks: Query<(
        Entity,
        &EntityTarget<Session>,
        &Children,
        Option<Ref<PageMetadata>>,
    )>,
    views: Query<
        (Option<Ref<PendingAgentChoice>>, Has<ChatSynced>),
        (With<SessionView>, Without<UiIpcBlocked>),
    >,
    bindings: Query<(&ChildOf, &EntityTarget<Session>), With<Binding>>,
    user_profiles: Query<Ref<Profile>, With<User>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    let user_profile = user_profiles.single().ok();
    let user_moved = user_profile.as_ref().is_some_and(Ref::is_changed);
    for (row, mut push) in &mut sessions {
        let sid = row.entity;
        let conv_changed = mem::take(&mut push.transcript_dirty)
            || row.children.as_ref().is_some_and(Ref::is_changed);
        let details_changed = mem::take(&mut push.loading_dirty)
            || row.approval.as_ref().is_some_and(Ref::is_changed)
            || row.error.as_ref().is_some_and(Ref::is_changed)
            || row.preparation.as_ref().is_some_and(Ref::is_changed)
            || row.authentication.as_ref().is_some_and(Ref::is_changed);
        let ctx_changed = user_moved
            || details_changed
            || row.agent_id.is_changed()
            || row.name.is_changed()
            || row.state.is_changed()
            || row.turn_meta.as_ref().is_some_and(Ref::is_changed)
            || row.profile.as_ref().is_some_and(Ref::is_changed)
            || row.imported.as_ref().is_some_and(Ref::is_changed)
            || row.title.as_ref().is_some_and(Ref::is_changed);
        let moved = ctx_changed || row.queue.is_changed();
        if !moved && !conv_changed && !push.pending {
            continue;
        }
        let mut target_views = Vec::new();
        for (stack, target, children, _) in &stacks {
            if EntityTargetOps(*target).entity() == sid {
                for entity in children.iter().filter(|e| views.contains(*e)) {
                    target_views.push((entity, stack));
                }
            }
        }
        if target_views.is_empty() {
            push.pending = true;
            continue;
        }
        let mut any_full = false;
        let elapsed = push.last.map(|last| now.saturating_duration_since(last));
        let due = bool::from(PushSchedule {
            streaming: matches!(*row.state, RunState::Streaming),
            urgent: moved,
            elapsed,
        });
        for (webview, stack) in target_views {
            let page_meta = stacks.get(stack).ok().and_then(|(_, _, _, m)| m);
            let Ok((choice, is_synced)) = views.get(webview) else {
                continue;
            };
            let ctx = [
                row.turn_meta.is_some(),
                row.profile.is_some(),
                row.imported.is_some(),
                row.title.is_some(),
                user_profile.is_some(),
                page_meta.is_some(),
                choice.is_some(),
            ];
            let init = bindings
                .iter()
                .any(|(p, t)| p.parent() == webview && EntityTargetOps(*t).entity() == sid);
            let state_changed = ctx_changed
                || conv_changed
                || page_meta.as_ref().is_some_and(Ref::is_changed)
                || choice.as_ref().is_some_and(Ref::is_changed);
            if row.queue.is_changed()
                && !state_changed
                && !push.pending
                && init
                && is_synced
                && ctx == push.context
            {
                commands.trigger(PublishQueueOnly {
                    webview,
                    session: sid,
                    paused: row.queue.paused,
                    now,
                });
            } else if !due {
                push.pending = true;
            } else {
                any_full = true;
                commands.trigger(ProjectChatView {
                    webview,
                    session: sid,
                    meta: page_meta.as_deref().cloned(),
                    choice: choice.as_deref().cloned(),
                    initialized: init,
                    ready_sync: false,
                    context: ctx,
                    now: Some(now),
                });
            }
        }
        if any_full {
            push.pending = false;
        }
    }
}

fn schedule_flush(
    sessions: Query<(Entity, &PushState, Has<Deadline<StreamFlush>>), With<Session>>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    views: Query<(), (With<SessionView>, Without<UiIpcBlocked>)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    for (session, push, has_deadline) in &sessions {
        let has_views = stacks.iter().any(|(target, children)| {
            EntityTargetOps(*target).entity() == session
                && children.iter().any(|entity| views.contains(entity))
        });
        if push.pending && has_views {
            if let Some(clock) = clock.as_deref()
                && !has_deadline
            {
                let elapsed = push
                    .last
                    .map(|last| now.saturating_duration_since(last))
                    .unwrap_or_default();
                let remaining = PushState::STREAM_INTERVAL
                    .saturating_sub(elapsed)
                    .max(Duration::from_millis(1));
                commands
                    .entity(session)
                    .insert(Deadline::<StreamFlush>::after(clock, remaining));
            }
        } else if has_deadline {
            commands.entity(session).remove::<Deadline<StreamFlush>>();
        }
    }
}
