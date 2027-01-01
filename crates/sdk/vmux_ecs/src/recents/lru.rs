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
pub struct RecentsSet(TypeId, TypeId);

#[vmux_ecs::phantom_default]
pub struct RecentsPlugin<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    PhantomData<fn() -> (K, T)>,
);

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Plugin
    for RecentsPlugin<K, T>
{
    fn build(&self, app: &mut App) {
        let set = RecentsSet::of::<K, T>();
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<RecentsList<K, T>>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Recents"), RecentsList::<K, T>::default()))
                    .id()
            });
        if world
            .query::<&RecentsConfig<K, T>>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(entity)
                .insert(RecentsConfig::<K, T>::default());
        }
        app.add_message::<RecordRecent<K, T>>()
            .add_message::<PinRecent<K, T>>()
            .add_message::<RemoveRecent<K, T>>()
            .add_message::<ClearRecents<K, T>>()
            .add_systems(
                Update,
                (
                    record::<K, T>.run_if(on_message::<RecordRecent<K, T>>),
                    pin::<K, T>.run_if(on_message::<PinRecent<K, T>>),
                    remove::<K, T>.run_if(on_message::<RemoveRecent<K, T>>),
                    clear::<K, T>.run_if(on_message::<ClearRecents<K, T>>),
                )
                    .chain()
                    .in_set(set),
            );
    }
}

#[derive(Component)]
pub struct RecentsConfig<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> {
    pub max_entries: usize,
    pub marker: PhantomData<fn() -> (K, T)>,
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Default
    for RecentsConfig<K, T>
{
    fn default() -> Self {
        Self {
            max_entries: 50,
            marker: PhantomData,
        }
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Clone
    for RecentsConfig<K, T>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Copy
    for RecentsConfig<K, T>
{
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> PartialEq
    for RecentsConfig<K, T>
{
    fn eq(&self, other: &Self) -> bool {
        self.max_entries == other.max_entries
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Eq
    for RecentsConfig<K, T>
{
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> fmt::Debug
    for RecentsConfig<K, T>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecentsConfig")
            .field("max_entries", &self.max_entries)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry<K, T> {
    pub key: K,
    pub value: T,
    pub pinned: bool,
    pub touched_at: i64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RecentsList<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> {
    pub entries: VecDeque<RecentEntry<K, T>>,
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Default
    for RecentsList<K, T>
{
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordRecent<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> {
    pub key: K,
    pub value: T,
}

#[derive(Message)]
pub struct PinRecent<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> {
    pub key: K,
    pub pinned: bool,
    pub marker: PhantomData<fn() -> T>,
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Clone
    for PinRecent<K, T>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            pinned: self.pinned,
            marker: PhantomData,
        }
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> PartialEq
    for PinRecent<K, T>
{
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.pinned == other.pinned
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Eq
    for PinRecent<K, T>
{
}

impl<K: Clone + Eq + fmt::Debug + Send + Sync + 'static, T: Clone + Send + Sync + 'static>
    fmt::Debug for PinRecent<K, T>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PinRecent")
            .field("key", &self.key)
            .field("pinned", &self.pinned)
            .finish()
    }
}

#[derive(Message)]
pub struct RemoveRecent<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> {
    pub key: K,
    pub marker: PhantomData<fn() -> T>,
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Clone
    for RemoveRecent<K, T>
{
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            marker: PhantomData,
        }
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> PartialEq
    for RemoveRecent<K, T>
{
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Eq
    for RemoveRecent<K, T>
{
}

impl<K: Clone + Eq + fmt::Debug + Send + Sync + 'static, T: Clone + Send + Sync + 'static>
    fmt::Debug for RemoveRecent<K, T>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoveRecent")
            .field("key", &self.key)
            .finish()
    }
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct ClearRecents<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    pub PhantomData<fn() -> (K, T)>,
);

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> PartialEq
    for ClearRecents<K, T>
{
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> Eq
    for ClearRecents<K, T>
{
}

impl<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static> fmt::Debug
    for ClearRecents<K, T>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClearRecents")
    }
}

fn record<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RecordRecent<K, T>>,
    configs: Query<&RecentsConfig<K, T>>,
    clock: Option<Res<Clock>>,
    mut lists: Query<&mut RecentsList<K, T>>,
) {
    let Some(mut list) = lists.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| i64::from(&*clock));
    for request in requests.read() {
        if config.max_entries == 0 {
            list.entries.clear();
            continue;
        }
        let mut pinned = false;
        if let Some(existing) = list
            .entries
            .iter()
            .position(|entry| entry.key == request.key)
            && let Some(removed) = list.entries.remove(existing)
        {
            pinned = removed.pinned;
        }
        list.entries.push_front(RecentEntry {
            key: request.key.clone(),
            value: request.value.clone(),
            pinned,
            touched_at: now,
        });
        while list.entries.len() > config.max_entries {
            if let Some(index) = list.entries.iter().rposition(|entry| !entry.pinned) {
                list.entries.remove(index);
            } else {
                list.entries.pop_back();
            }
        }
    }
}

fn pin<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<PinRecent<K, T>>,
    mut lists: Query<&mut RecentsList<K, T>>,
) {
    let Some(mut list) = lists.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        if let Some(entry) = list
            .entries
            .iter_mut()
            .find(|entry| entry.key == request.key)
        {
            entry.pinned = request.pinned;
        }
    }
}

fn remove<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RemoveRecent<K, T>>,
    mut lists: Query<&mut RecentsList<K, T>>,
) {
    let Some(mut list) = lists.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        list.entries.retain(|entry| entry.key != request.key);
    }
}

fn clear<K: Clone + Eq + Send + Sync + 'static, T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ClearRecents<K, T>>,
    mut lists: Query<&mut RecentsList<K, T>>,
) {
    let Some(mut list) = lists.iter_mut().next() else {
        return;
    };
    if requests.read().next().is_some() {
        list.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use vmux_time::{ClockAdvanced, Instant};

    fn recents_app(clock: Clock, max_entries: usize) -> App {
        let mut app = App::new();
        app.insert_resource(clock)
            .add_plugins(RecentsPlugin::<String, String>::default());
        *app.world_mut()
            .query::<&mut RecentsConfig<String, String>>()
            .single_mut(app.world_mut())
            .unwrap() = RecentsConfig::<String, String> {
            max_entries,
            marker: PhantomData,
        };
        app
    }

    #[test]
    fn dedupes_to_front_respects_pin_eviction_and_removes_or_clears() {
        let clock = Clock::from((Instant::now(), 5_000));
        let mut app = recents_app(clock.clone(), 3);

        for (key, value) in [("a", "A1"), ("b", "B1"), ("c", "C1")] {
            app.world_mut().write_message(RecordRecent {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
        app.update();

        let keys: Vec<String> = app
            .world_mut()
            .query::<&RecentsList<String, String>>()
            .single(app.world())
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.key.clone())
            .collect();
        assert_eq!(keys, ["c", "b", "a"]);

        app.world_mut().write_message(PinRecent::<String, String> {
            key: "a".into(),
            pinned: true,
            marker: PhantomData,
        });
        app.update();

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(2)));
        app.world_mut().write_message(RecordRecent {
            key: "d".to_string(),
            value: "D1".to_string(),
        });
        app.update();

        let entries = app
            .world_mut()
            .query::<&RecentsList<String, String>>()
            .single(app.world())
            .unwrap()
            .entries
            .clone();
        let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(keys, ["d", "c", "a"]);
        assert!(entries[2].pinned);
        assert_eq!(entries[0].touched_at, 7_000);

        app.world_mut().write_message(RecordRecent {
            key: "a".to_string(),
            value: "A2".to_string(),
        });
        app.update();
        let entries = app
            .world_mut()
            .query::<&RecentsList<String, String>>()
            .single(app.world())
            .unwrap()
            .entries
            .clone();
        assert_eq!(entries[0].key, "a");
        assert_eq!(entries[0].value, "A2");
        assert!(entries[0].pinned);

        app.world_mut()
            .write_message(RemoveRecent::<String, String> {
                key: "c".into(),
                marker: PhantomData,
            });
        app.update();
        let keys: Vec<String> = app
            .world_mut()
            .query::<&RecentsList<String, String>>()
            .single(app.world())
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.key.clone())
            .collect();
        assert_eq!(keys, ["a", "d"]);

        app.world_mut()
            .write_message(ClearRecents::<String, String>::default());
        app.update();
        assert!(
            app.world_mut()
                .query::<&RecentsList<String, String>>()
                .single(app.world())
                .unwrap()
                .entries
                .is_empty()
        );
    }
}
