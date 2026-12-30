use std::any::TypeId;
use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_time::Clock;

use crate::UnixMillis;

#[vmux_ecs::system_set(typed)]
pub struct ArchiveSet(TypeId);

#[vmux_ecs::phantom_default]
pub struct ArchivePlugin<T: Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> Plugin for ArchivePlugin<T> {
    fn build(&self, app: &mut App) {
        let set = ArchiveSet::of::<T>();
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<ArchivedItems<T>>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Archive"), ArchivedItems::<T>::default()))
                    .id()
            });
        if world
            .query::<&ArchiveConfig<T>>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(entity)
                .insert(ArchiveConfig::<T>::default());
        }
        app.add_message::<ArchiveItem<T>>()
            .add_message::<RestoreLatestArchived<T>>()
            .add_message::<ArchiveRestored<T>>()
            .add_message::<ClearArchived<T>>()
            .add_systems(
                Update,
                (
                    push::<T>.run_if(on_message::<ArchiveItem<T>>),
                    restore_latest::<T>.run_if(on_message::<RestoreLatestArchived<T>>),
                    clear::<T>.run_if(on_message::<ClearArchived<T>>),
                )
                    .chain()
                    .in_set(set),
            );
    }
}

#[derive(Component)]
pub struct ArchiveConfig<T: Clone + Send + Sync + 'static> {
    pub max_entries: usize,
    pub max_bytes: Option<usize>,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Clone + Send + Sync + 'static> Default for ArchiveConfig<T> {
    fn default() -> Self {
        Self {
            max_entries: 50,
            max_bytes: None,
            marker: PhantomData,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Clone for ArchiveConfig<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + Send + Sync + 'static> Copy for ArchiveConfig<T> {}

impl<T: Clone + Send + Sync + 'static> PartialEq for ArchiveConfig<T> {
    fn eq(&self, other: &Self) -> bool {
        self.max_entries == other.max_entries && self.max_bytes == other.max_bytes
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for ArchiveConfig<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for ArchiveConfig<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveConfig")
            .field("max_entries", &self.max_entries)
            .field("max_bytes", &self.max_bytes)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedEntry<T> {
    pub id: u64,
    pub label: String,
    pub payload: T,
    pub size_bytes: usize,
    pub archived_at: i64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ArchivedItems<T: Clone + Send + Sync + 'static> {
    pub next_id: u64,
    pub total_bytes: usize,
    pub entries: VecDeque<ArchivedEntry<T>>,
}

impl<T: Clone + Send + Sync + 'static> Default for ArchivedItems<T> {
    fn default() -> Self {
        Self {
            next_id: 1,
            total_bytes: 0,
            entries: VecDeque::new(),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ArchiveItem<T: Clone + Send + Sync + 'static> {
    pub label: String,
    pub payload: T,
    pub size_bytes: usize,
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct RestoreLatestArchived<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for RestoreLatestArchived<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for RestoreLatestArchived<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for RestoreLatestArchived<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RestoreLatestArchived")
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRestored<T: Clone + Send + Sync + 'static> {
    pub entry: ArchivedEntry<T>,
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct ClearArchived<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for ClearArchived<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for ClearArchived<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for ClearArchived<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClearArchived")
    }
}

fn push<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ArchiveItem<T>>,
    configs: Query<&ArchiveConfig<T>>,
    clock: Option<Res<Clock>>,
    mut items_q: Query<&mut ArchivedItems<T>>,
) {
    let Some(mut items) = items_q.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| clock.unix_millis());
    for request in requests.read() {
        if config.max_entries == 0 {
            items.entries.clear();
            items.total_bytes = 0;
            continue;
        }
        if config
            .max_bytes
            .is_some_and(|budget| request.size_bytes > budget)
        {
            continue;
        }
        let id = items.next_id;
        items.next_id = items.next_id.saturating_add(1);
        items.total_bytes = items.total_bytes.saturating_add(request.size_bytes);
        items.entries.push_back(ArchivedEntry {
            id,
            label: request.label.clone(),
            payload: request.payload.clone(),
            size_bytes: request.size_bytes,
            archived_at: now,
        });
        while items.entries.len() > config.max_entries
            || config
                .max_bytes
                .is_some_and(|budget| items.total_bytes > budget)
        {
            let Some(evicted) = items.entries.pop_front() else {
                items.total_bytes = 0;
                break;
            };
            items.total_bytes = items.total_bytes.saturating_sub(evicted.size_bytes);
        }
    }
}

fn restore_latest<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RestoreLatestArchived<T>>,
    mut items_q: Query<&mut ArchivedItems<T>>,
    mut restored: MessageWriter<ArchiveRestored<T>>,
) {
    let Some(mut items) = items_q.iter_mut().next() else {
        return;
    };
    for _ in requests.read() {
        let Some(entry) = items.entries.pop_back() else {
            continue;
        };
        items.total_bytes = items.total_bytes.saturating_sub(entry.size_bytes);
        restored.write(ArchiveRestored { entry });
    }
}

fn clear<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ClearArchived<T>>,
    mut items_q: Query<&mut ArchivedItems<T>>,
) {
    let Some(mut items) = items_q.iter_mut().next() else {
        return;
    };
    if requests.read().next().is_some() {
        items.entries.clear();
        items.total_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_time::Instant;

    #[test]
    fn lifo_restore_and_entry_plus_byte_budget_eviction() {
        let clock = Clock::fake_at(Instant::now(), 9_000);
        let mut app = App::new();
        app.insert_resource(clock)
            .add_plugins(ArchivePlugin::<String>::default());
        *app.world_mut()
            .query::<&mut ArchiveConfig<String>>()
            .single_mut(app.world_mut())
            .unwrap() = ArchiveConfig::<String> {
            max_entries: 3,
            max_bytes: Some(100),
            marker: PhantomData,
        };

        app.world_mut().write_message(ArchiveItem {
            label: "oversized".into(),
            payload: "too-big".to_string(),
            size_bytes: 150,
        });
        app.world_mut().write_message(ArchiveItem {
            label: "first".into(),
            payload: "one".to_string(),
            size_bytes: 40,
        });
        app.world_mut().write_message(ArchiveItem {
            label: "second".into(),
            payload: "two".to_string(),
            size_bytes: 40,
        });
        app.world_mut().write_message(ArchiveItem {
            label: "third".into(),
            payload: "three".to_string(),
            size_bytes: 40,
        });
        app.update();

        let items = app
            .world_mut()
            .query::<&ArchivedItems<String>>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(items.entries.len(), 2);
        assert_eq!(items.total_bytes, 80);
        assert_eq!(items.entries[0].payload, "two");
        assert_eq!(items.entries[1].payload, "three");

        app.world_mut()
            .write_message(RestoreLatestArchived::<String>::default());
        app.update();

        let restored: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ArchiveRestored<String>>>()
            .drain()
            .collect();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].entry.payload, "three");
        assert_eq!(restored[0].entry.archived_at, 9_000);

        let items = app
            .world_mut()
            .query::<&ArchivedItems<String>>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(items.entries.len(), 1);
        assert_eq!(items.total_bytes, 40);
        assert_eq!(items.entries[0].payload, "two");

        app.world_mut()
            .write_message(ClearArchived::<String>::default());
        app.update();
        let items = app
            .world_mut()
            .query::<&ArchivedItems<String>>()
            .single(app.world())
            .unwrap()
            .clone();
        assert!(items.entries.is_empty());
        assert_eq!(items.total_bytes, 0);
    }

    #[test]
    fn entry_cap_evicts_oldest_when_byte_budget_is_unbounded() {
        let mut app = App::new();
        app.add_plugins(ArchivePlugin::<String>::default());
        *app.world_mut()
            .query::<&mut ArchiveConfig<String>>()
            .single_mut(app.world_mut())
            .unwrap() = ArchiveConfig::<String> {
            max_entries: 2,
            max_bytes: None,
            marker: PhantomData,
        };

        for name in ["a", "b", "c"] {
            app.world_mut().write_message(ArchiveItem {
                label: name.into(),
                payload: name.to_string(),
                size_bytes: 10,
            });
        }
        app.update();

        let items = app
            .world_mut()
            .query::<&ArchivedItems<String>>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(items.entries.len(), 2);
        assert_eq!(items.total_bytes, 20);
        assert_eq!(items.entries[0].payload, "b");
        assert_eq!(items.entries[1].payload, "c");
    }
}
