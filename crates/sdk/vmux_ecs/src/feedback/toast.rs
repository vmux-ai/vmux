use std::collections::VecDeque;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_time::Clock;

use crate::UnixMillis;

#[vmux_ecs::system_set]
pub struct ToastSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ToastPhase {
    Mutate,
    Resolve,
}

pub struct ToastPlugin;

impl Plugin for ToastPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<ToastQueue>>()
            .iter(app.world())
            .next()
            .is_some()
        {
            return;
        }
        let world = app.world_mut();
        let entity = world
            .spawn((Name::new("Toast queue"), ToastQueue::default()))
            .id();
        if world.query::<&ToastConfig>().iter(world).next().is_none() {
            world.entity_mut(entity).insert(ToastConfig::default());
        }
        app.add_message::<PushToast>()
            .add_message::<DismissToast>()
            .add_message::<DismissAllToasts>()
            .add_message::<TriggerToastAction>()
            .add_message::<ToastActionTriggered>()
            .configure_sets(
                Update,
                (ToastPhase::Mutate, ToastPhase::Resolve)
                    .chain()
                    .in_set(ToastSet),
            )
            .add_systems(
                Update,
                (
                    push.run_if(on_message::<PushToast>),
                    dismiss.run_if(on_message::<DismissToast>),
                    dismiss_all.run_if(on_message::<DismissAllToasts>),
                )
                    .chain()
                    .in_set(ToastPhase::Mutate),
            )
            .add_systems(
                Update,
                (
                    trigger_action.run_if(on_message::<TriggerToastAction>),
                    expire,
                )
                    .chain()
                    .in_set(ToastPhase::Resolve),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToastSeverity {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastConfig {
    pub max_entries: usize,
    pub default_auto_dismiss_ms: Option<u64>,
}

impl Default for ToastConfig {
    fn default() -> Self {
        Self {
            max_entries: 5,
            default_auto_dismiss_ms: Some(5_000),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastEntry {
    pub id: u64,
    pub severity: ToastSeverity,
    pub title: String,
    pub detail: Option<String>,
    pub undo_token: Option<String>,
    pub action_label: Option<String>,
    pub created_at_ms: i64,
    pub auto_dismiss_ms: Option<u64>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ToastQueue {
    pub next_id: u64,
    pub entries: VecDeque<ToastEntry>,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self {
            next_id: 1,
            entries: VecDeque::new(),
        }
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct PushToast {
    pub severity: ToastSeverity,
    pub title: String,
    pub detail: Option<String>,
    pub undo_token: Option<String>,
    pub action_label: Option<String>,
    pub auto_dismiss_ms: Option<u64>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DismissToast {
    pub id: u64,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DismissAllToasts;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerToastAction {
    pub id: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToastActionTriggered {
    pub id: u64,
    pub undo_token: Option<String>,
    pub action_label: Option<String>,
}

fn push(
    mut requests: MessageReader<PushToast>,
    configs: Query<&ToastConfig>,
    clock: Option<Res<Clock>>,
    mut queues: Query<&mut ToastQueue>,
) {
    let Some(mut queue) = queues.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| i64::from(&*clock));
    for request in requests.read() {
        if config.max_entries == 0 {
            queue.entries.clear();
            continue;
        }
        let id = queue.next_id;
        queue.next_id = queue.next_id.saturating_add(1);
        let auto_dismiss_ms = match request.auto_dismiss_ms {
            Some(0) => None,
            Some(ms) => Some(ms),
            None => config.default_auto_dismiss_ms.filter(|ms| *ms > 0),
        };
        queue.entries.push_back(ToastEntry {
            id,
            severity: request.severity,
            title: request.title.clone(),
            detail: request.detail.clone(),
            undo_token: request.undo_token.clone(),
            action_label: request.action_label.clone(),
            created_at_ms: now,
            auto_dismiss_ms,
        });
        while queue.entries.len() > config.max_entries {
            queue.entries.pop_front();
        }
    }
}

fn dismiss(mut requests: MessageReader<DismissToast>, mut queues: Query<&mut ToastQueue>) {
    let Some(mut queue) = queues.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        queue.entries.retain(|entry| entry.id != request.id);
    }
}

fn dismiss_all(mut requests: MessageReader<DismissAllToasts>, mut queues: Query<&mut ToastQueue>) {
    let Some(mut queue) = queues.iter_mut().next() else {
        return;
    };
    if requests.read().next().is_some() {
        queue.entries.clear();
    }
}

fn trigger_action(
    mut requests: MessageReader<TriggerToastAction>,
    mut queues: Query<&mut ToastQueue>,
    mut triggered: MessageWriter<ToastActionTriggered>,
) {
    let Some(mut queue) = queues.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        let Some(index) = queue
            .entries
            .iter()
            .position(|entry| entry.id == request.id)
        else {
            continue;
        };
        let Some(entry) = queue.entries.remove(index) else {
            continue;
        };
        triggered.write(ToastActionTriggered {
            id: entry.id,
            undo_token: entry.undo_token,
            action_label: entry.action_label,
        });
    }
}

fn expire(clock: Option<Res<Clock>>, mut queues: Query<&mut ToastQueue>) {
    let Some(mut queue) = queues.iter_mut().next() else {
        return;
    };
    if queue.entries.is_empty() {
        return;
    }
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| i64::from(&*clock));
    queue.entries.retain(|entry| {
        let Some(ttl_ms) = entry.auto_dismiss_ms else {
            return true;
        };
        let ttl = ttl_ms.min(i64::MAX as u64) as i64;
        now < entry.created_at_ms.saturating_add(ttl)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use std::time::Duration;

    use vmux_time::{ClockAdvanced, Instant};

    #[test]
    fn enforces_capacity_auto_dismiss_and_action_trigger() {
        let clock = Clock::from((Instant::now(), 10_000));
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((ToastPlugin, ToastPlugin));
        *app.world_mut()
            .query::<&mut ToastConfig>()
            .single_mut(app.world_mut())
            .unwrap() = ToastConfig {
            max_entries: 2,
            default_auto_dismiss_ms: Some(4_000),
        };

        for title in ["First", "Second", "Third"] {
            app.world_mut().write_message(PushToast {
                severity: ToastSeverity::Success,
                title: title.into(),
                ..Default::default()
            });
        }
        app.update();

        let titles: Vec<String> = app
            .world_mut()
            .query::<&ToastQueue>()
            .single(app.world())
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.title.clone())
            .collect();
        assert_eq!(titles, ["Second", "Third"]);

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(3)));
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ToastQueue>()
                .single(app.world())
                .unwrap()
                .entries
                .len(),
            2
        );

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
        app.update();
        assert!(
            app.world_mut()
                .query::<&ToastQueue>()
                .single(app.world())
                .unwrap()
                .entries
                .is_empty()
        );

        app.world_mut().write_message(PushToast {
            severity: ToastSeverity::Warning,
            title: "Item removed".into(),
            undo_token: Some("undo:item:7".into()),
            action_label: Some("Undo".into()),
            auto_dismiss_ms: Some(0),
            ..Default::default()
        });
        app.update();

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(60)));
        app.update();
        let entry_id = app
            .world_mut()
            .query::<&ToastQueue>()
            .single(app.world())
            .unwrap()
            .entries[0]
            .id;

        app.world_mut()
            .write_message(TriggerToastAction { id: entry_id });
        app.update();

        assert!(
            app.world_mut()
                .query::<&ToastQueue>()
                .single(app.world())
                .unwrap()
                .entries
                .is_empty()
        );
        let events: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ToastActionTriggered>>()
            .drain()
            .collect();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, entry_id);
        assert_eq!(events[0].undo_token.as_deref(), Some("undo:item:7"));
        assert_eq!(events[0].action_label.as_deref(), Some("Undo"));
    }
}
