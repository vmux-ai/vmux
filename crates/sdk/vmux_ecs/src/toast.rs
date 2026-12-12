use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_time::{Clock, ClockOps, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};

use crate::Order;

struct ToastExpiry;

pub struct ToastPlugin;

impl Plugin for ToastPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<ToastExpiry>::default())
            .init_resource::<ToastSequence>()
            .add_message::<ToastPushRequest>()
            .add_message::<ToastDismissRequest>()
            .add_message::<ToastDismissAllRequest>()
            .add_message::<ToastPauseRequest>()
            .add_message::<ToastResumeRequest>()
            .configure_sets(
                Update,
                (ToastSet::Push, ToastSet::Dismiss, ToastSet::Expire).chain(),
            )
            .add_observer(on_expiry)
            .add_systems(Update, push.in_set(ToastSet::Push))
            .add_systems(
                Update,
                (pause, resume, dismiss, dismiss_all)
                    .chain()
                    .in_set(ToastSet::Dismiss),
            )
            .add_systems(Update, expire.in_set(ToastSet::Expire));
    }
}

#[crate::system_set]
pub enum ToastSet {
    Push,
    Dismiss,
    Expire,
}

#[derive(Resource, Default)]
struct ToastSequence {
    next: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ToastEntry {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub tone: ToastTone,
    pub action_label: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastExpiresAt {
    pub expires_at_ms: i64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastPaused {
    pub remaining_ms: i64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToastPauseRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToastResumeRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToastPushRequest {
    pub id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub tone: ToastTone,
    pub action_label: Option<String>,
    pub ttl_ms: Option<i64>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToastDismissRequest {
    pub id: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastDismissAllRequest;

fn push(
    mut requests: MessageReader<ToastPushRequest>,
    mut sequence: ResMut<ToastSequence>,
    mut existing: Query<(Entity, &mut ToastEntry)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    let mut existing_ttl = HashMap::<Entity, Option<(i64, u64)>>::new();
    let mut spawned = HashMap::<String, (Entity, ToastEntry, u32, Option<(i64, u64)>)>::new();
    for request in requests.read() {
        let id = match &request.id {
            Some(explicit) if !explicit.is_empty() => explicit.clone(),
            _ => {
                sequence.next = sequence.next.saturating_add(1);
                format!("toast-{}", sequence.next)
            }
        };
        let ttl_info = request
            .ttl_ms
            .filter(|ttl| *ttl > 0)
            .map(|ttl| (now.saturating_add(ttl), ttl as u64));

        let mut updated = false;
        for (entity, mut entry) in &mut existing {
            if entry.id != id {
                continue;
            }
            entry.title = request.title.clone();
            entry.detail = request.detail.clone();
            entry.tone = request.tone;
            entry.action_label = request.action_label.clone();
            existing_ttl.insert(entity, ttl_info);
            updated = true;
            break;
        }
        if updated {
            continue;
        }
        if let Some((_, entry, _, expiry)) = spawned.get_mut(&id) {
            entry.title = request.title.clone();
            entry.detail = request.detail.clone();
            entry.tone = request.tone;
            entry.action_label = request.action_label.clone();
            *expiry = ttl_info;
            continue;
        }

        sequence.next = sequence.next.saturating_add(1);
        let order = u32::try_from(sequence.next).unwrap_or(u32::MAX);
        let entity = commands.spawn_empty().id();
        let entry = ToastEntry {
            id: id.clone(),
            title: request.title.clone(),
            detail: request.detail.clone(),
            tone: request.tone,
            action_label: request.action_label.clone(),
        };
        spawned.insert(id, (entity, entry, order, ttl_info));
    }
    for (entity, ttl_info) in existing_ttl {
        commands.entity(entity).try_remove::<ToastPaused>();
        match ttl_info {
            Some((at, ttl_ms)) => {
                commands.entity(entity).try_insert((
                    ToastExpiresAt { expires_at_ms: at },
                    Deadline::<ToastExpiry>::after(&clock, Duration::from_millis(ttl_ms)),
                ));
            }
            None => {
                commands
                    .entity(entity)
                    .try_remove::<(ToastExpiresAt, Deadline<ToastExpiry>)>();
            }
        }
    }
    for (_, (entity, entry, order, ttl_info)) in spawned {
        commands.entity(entity).try_insert((entry, Order(order)));
        if let Some((at, ttl_ms)) = ttl_info {
            commands.entity(entity).try_insert((
                ToastExpiresAt { expires_at_ms: at },
                Deadline::<ToastExpiry>::after(&clock, Duration::from_millis(ttl_ms)),
            ));
        }
    }
}

fn pause(
    mut requests: MessageReader<ToastPauseRequest>,
    toasts: Query<(Entity, &ToastEntry, &ToastExpiresAt), Without<ToastPaused>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for request in requests.read() {
        for (entity, entry, expires) in &toasts {
            if entry.id != request.id {
                continue;
            }
            let remaining = expires.expires_at_ms.saturating_sub(now).max(1);
            commands
                .entity(entity)
                .try_remove::<(ToastExpiresAt, Deadline<ToastExpiry>)>();
            commands.entity(entity).try_insert(ToastPaused {
                remaining_ms: remaining,
            });
        }
    }
}

fn resume(
    mut requests: MessageReader<ToastResumeRequest>,
    toasts: Query<(Entity, &ToastEntry, &ToastPaused)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for request in requests.read() {
        for (entity, entry, paused) in &toasts {
            if entry.id != request.id {
                continue;
            }
            let remaining = paused.remaining_ms.max(1);
            commands.entity(entity).try_remove::<ToastPaused>();
            commands.entity(entity).try_insert((
                ToastExpiresAt {
                    expires_at_ms: now.saturating_add(remaining),
                },
                Deadline::<ToastExpiry>::after(&clock, Duration::from_millis(remaining as u64)),
            ));
        }
    }
}

fn dismiss(
    mut requests: MessageReader<ToastDismissRequest>,
    toasts: Query<(Entity, &ToastEntry)>,
    mut commands: Commands,
) {
    let mut dismissed = HashSet::new();
    for request in requests.read() {
        for (entity, entry) in &toasts {
            if entry.id == request.id && dismissed.insert(entity) {
                commands.entity(entity).try_despawn();
            }
        }
    }
}

fn dismiss_all(
    mut requests: MessageReader<ToastDismissAllRequest>,
    toasts: Query<Entity, With<ToastEntry>>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    for entity in &toasts {
        commands.entity(entity).try_despawn();
    }
}

fn on_expiry(
    trigger: On<DeadlineReached<ToastExpiry>>,
    toasts: Query<(), With<ToastEntry>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    if toasts.contains(entity) {
        commands.entity(entity).try_despawn();
    }
}

fn expire(
    toasts: Query<(Entity, &ToastExpiresAt), With<ToastEntry>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = ClockOps(&clock).unix_millis();
    for (entity, expires) in &toasts {
        if now >= expires.expires_at_ms {
            commands.entity(entity).try_despawn();
        }
    }
}
