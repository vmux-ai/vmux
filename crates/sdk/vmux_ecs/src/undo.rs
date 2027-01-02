use std::any::TypeId;
use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;

use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_time::Clock;

use crate::UnixMillis;

#[vmux_ecs::system_set(typed)]
pub struct UndoSet(TypeId);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct UndoHistoryPhase(TypeId);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct UndoToastPhase(TypeId);

#[vmux_ecs::phantom_default]
pub struct UndoPlugin<T: Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> Plugin for UndoPlugin<T> {
    fn build(&self, app: &mut App) {
        let set = UndoSet::of::<T>();
        let ty = TypeId::of::<T>();
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<UndoStack<T>>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Undo"), UndoStack::<T>::default()))
                    .id()
            });
        if world.query::<&UndoConfig<T>>().iter(world).next().is_none() {
            world.entity_mut(entity).insert(UndoConfig::<T>::default());
        }
        if world.query::<&UndoToast<T>>().iter(world).next().is_none() {
            world.entity_mut(entity).insert(UndoToast::<T>::default());
        }
        app.add_message::<RecordUndo<T>>()
            .add_message::<UndoRequest<T>>()
            .add_message::<RedoRequest<T>>()
            .add_message::<ClearUndo<T>>()
            .add_message::<UndoApplied<T>>()
            .add_message::<RedoApplied<T>>()
            .add_message::<DismissUndoToast<T>>()
            .configure_sets(
                Update,
                (UndoHistoryPhase(ty), UndoToastPhase(ty))
                    .chain()
                    .in_set(set),
            )
            .add_systems(
                Update,
                (
                    record::<T>.run_if(on_message::<RecordUndo<T>>),
                    undo::<T>.run_if(on_message::<UndoRequest<T>>),
                    redo::<T>.run_if(on_message::<RedoRequest<T>>),
                    clear::<T>.run_if(on_message::<ClearUndo<T>>),
                )
                    .chain()
                    .in_set(UndoHistoryPhase(ty)),
            )
            .add_systems(
                Update,
                (
                    dismiss_toast::<T>.run_if(on_message::<DismissUndoToast<T>>),
                    expire_toast::<T>,
                )
                    .chain()
                    .in_set(UndoToastPhase(ty)),
            );
    }
}

#[derive(Component)]
pub struct UndoConfig<T: Clone + Send + Sync + 'static> {
    pub max_entries: usize,
    pub toast_ttl: Duration,
    pub marker: PhantomData<fn() -> T>,
}

impl<T: Clone + Send + Sync + 'static> Default for UndoConfig<T> {
    fn default() -> Self {
        Self {
            max_entries: 100,
            toast_ttl: Duration::from_secs(5),
            marker: PhantomData,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Clone for UndoConfig<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + Send + Sync + 'static> Copy for UndoConfig<T> {}

impl<T: Clone + Send + Sync + 'static> PartialEq for UndoConfig<T> {
    fn eq(&self, other: &Self) -> bool {
        self.max_entries == other.max_entries && self.toast_ttl == other.toast_ttl
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for UndoConfig<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for UndoConfig<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UndoConfig")
            .field("max_entries", &self.max_entries)
            .field("toast_ttl", &self.toast_ttl)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoEntry<T> {
    pub id: u64,
    pub label: String,
    pub payload: T,
    pub recorded_at: i64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct UndoStack<T: Clone + Send + Sync + 'static> {
    pub next_id: u64,
    pub undo: VecDeque<UndoEntry<T>>,
    pub redo: VecDeque<UndoEntry<T>>,
}

impl<T: Clone + Send + Sync + 'static> Default for UndoStack<T> {
    fn default() -> Self {
        Self {
            next_id: 1,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct UndoToast<T: Clone + Send + Sync + 'static> {
    pub entry: Option<UndoEntry<T>>,
    pub expires_at: Option<i64>,
}

impl<T: Clone + Send + Sync + 'static> Default for UndoToast<T> {
    fn default() -> Self {
        Self {
            entry: None,
            expires_at: None,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordUndo<T: Clone + Send + Sync + 'static> {
    pub label: String,
    pub payload: T,
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct UndoRequest<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for UndoRequest<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for UndoRequest<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for UndoRequest<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("UndoRequest")
    }
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct RedoRequest<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for RedoRequest<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for RedoRequest<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for RedoRequest<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RedoRequest")
    }
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct ClearUndo<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for ClearUndo<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for ClearUndo<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for ClearUndo<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClearUndo")
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct UndoApplied<T: Clone + Send + Sync + 'static> {
    pub entry: UndoEntry<T>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RedoApplied<T: Clone + Send + Sync + 'static> {
    pub entry: UndoEntry<T>,
}

#[derive(Message)]
#[vmux_ecs::phantom_default(clone, copy)]
pub struct DismissUndoToast<T: Clone + Send + Sync + 'static>(pub PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> PartialEq for DismissUndoToast<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + Send + Sync + 'static> Eq for DismissUndoToast<T> {}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for DismissUndoToast<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DismissUndoToast")
    }
}

fn record<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RecordUndo<T>>,
    configs: Query<&UndoConfig<T>>,
    clock: Option<Res<Clock>>,
    mut stacks: Query<&mut UndoStack<T>>,
    mut toasts: Query<&mut UndoToast<T>>,
) {
    let Some(mut stack) = stacks.iter_mut().next() else {
        return;
    };
    let Some(mut toast) = toasts.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| i64::from(&*clock));
    let ttl_ms = config.toast_ttl.as_millis().min(i64::MAX as u128) as i64;
    for request in requests.read() {
        stack.redo.clear();
        if config.max_entries == 0 {
            stack.undo.clear();
            toast.entry = None;
            toast.expires_at = None;
            continue;
        }
        let id = stack.next_id;
        stack.next_id = stack.next_id.saturating_add(1);
        let entry = UndoEntry {
            id,
            label: request.label.clone(),
            payload: request.payload.clone(),
            recorded_at: now,
        };
        stack.undo.push_back(entry.clone());
        while stack.undo.len() > config.max_entries {
            stack.undo.pop_front();
        }
        if config.toast_ttl.is_zero() {
            toast.entry = None;
            toast.expires_at = None;
        } else {
            toast.entry = Some(entry);
            toast.expires_at = Some(now.saturating_add(ttl_ms));
        }
    }
}

fn undo<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<UndoRequest<T>>,
    configs: Query<&UndoConfig<T>>,
    mut stacks: Query<&mut UndoStack<T>>,
    mut toasts: Query<&mut UndoToast<T>>,
    mut applied: MessageWriter<UndoApplied<T>>,
) {
    let Some(mut stack) = stacks.iter_mut().next() else {
        return;
    };
    let Some(mut toast) = toasts.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    for _ in requests.read() {
        let Some(entry) = stack.undo.pop_back() else {
            continue;
        };
        if config.max_entries > 0 {
            stack.redo.push_back(entry.clone());
            while stack.redo.len() > config.max_entries {
                stack.redo.pop_front();
            }
        }
        toast.entry = None;
        toast.expires_at = None;
        applied.write(UndoApplied { entry });
    }
}

fn redo<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RedoRequest<T>>,
    configs: Query<&UndoConfig<T>>,
    mut stacks: Query<&mut UndoStack<T>>,
    mut toasts: Query<&mut UndoToast<T>>,
    mut applied: MessageWriter<RedoApplied<T>>,
) {
    let Some(mut stack) = stacks.iter_mut().next() else {
        return;
    };
    let Some(mut toast) = toasts.iter_mut().next() else {
        return;
    };
    let config = configs.iter().next().copied().unwrap_or_default();
    for _ in requests.read() {
        let Some(entry) = stack.redo.pop_back() else {
            continue;
        };
        if config.max_entries > 0 {
            stack.undo.push_back(entry.clone());
            while stack.undo.len() > config.max_entries {
                stack.undo.pop_front();
            }
        }
        toast.entry = None;
        toast.expires_at = None;
        applied.write(RedoApplied { entry });
    }
}

fn clear<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ClearUndo<T>>,
    mut stacks: Query<&mut UndoStack<T>>,
    mut toasts: Query<&mut UndoToast<T>>,
) {
    if requests.read().next().is_none() {
        return;
    }
    if let Some(mut stack) = stacks.iter_mut().next() {
        stack.undo.clear();
        stack.redo.clear();
    }
    if let Some(mut toast) = toasts.iter_mut().next() {
        toast.entry = None;
        toast.expires_at = None;
    }
}

fn dismiss_toast<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<DismissUndoToast<T>>,
    mut toasts: Query<&mut UndoToast<T>>,
) {
    if requests.read().next().is_none() {
        return;
    }
    if let Some(mut toast) = toasts.iter_mut().next() {
        toast.entry = None;
        toast.expires_at = None;
    }
}

fn expire_toast<T: Clone + Send + Sync + 'static>(
    clock: Option<Res<Clock>>,
    mut toasts: Query<&mut UndoToast<T>>,
) {
    let Some(mut toast) = toasts.iter_mut().next() else {
        return;
    };
    let Some(expires_at) = toast.expires_at else {
        return;
    };
    let now = clock.map_or_else(|| UnixMillis::now().0, |clock| i64::from(&*clock));
    if now >= expires_at {
        toast.entry = None;
        toast.expires_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_time::{ClockAdvanced, Instant};

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct TestOp(String);

    fn undo_app(clock: Clock, max_entries: usize, toast_ttl: Duration) -> App {
        let mut app = App::new();
        app.insert_resource(clock)
            .add_plugins(UndoPlugin::<TestOp>::default());
        *app.world_mut()
            .query::<&mut UndoConfig<TestOp>>()
            .single_mut(app.world_mut())
            .unwrap() = UndoConfig::<TestOp> {
            max_entries,
            toast_ttl,
            marker: PhantomData,
        };
        app
    }

    fn stack_of(app: &mut App) -> UndoStack<TestOp> {
        app.world_mut()
            .query::<&UndoStack<TestOp>>()
            .single(app.world())
            .unwrap()
            .clone()
    }

    fn toast_of(app: &mut App) -> UndoToast<TestOp> {
        app.world_mut()
            .query::<&UndoToast<TestOp>>()
            .single(app.world())
            .unwrap()
            .clone()
    }

    #[test]
    fn bounded_history_evicts_oldest_and_record_clears_redo() {
        let clock = Clock::from((Instant::now(), 1_000));
        let mut app = undo_app(clock, 2, Duration::from_secs(5));

        for name in ["first", "second", "third"] {
            app.world_mut().write_message(RecordUndo {
                label: format!("Delete {name}"),
                payload: TestOp(name.to_string()),
            });
        }
        app.update();

        let stack = stack_of(&mut app);
        assert_eq!(stack.undo.len(), 2);
        assert_eq!(stack.undo[0].payload, TestOp("second".into()));
        assert_eq!(stack.undo[1].payload, TestOp("third".into()));
        assert!(stack.redo.is_empty());

        app.world_mut()
            .write_message(UndoRequest::<TestOp>::default());
        app.update();
        assert_eq!(stack_of(&mut app).redo.len(), 1);

        app.world_mut().write_message(RecordUndo {
            label: "Delete fourth".into(),
            payload: TestOp("fourth".into()),
        });
        app.update();

        let stack = stack_of(&mut app);
        assert!(stack.redo.is_empty());
        assert_eq!(stack.undo.len(), 2);
        assert_eq!(stack.undo[0].payload, TestOp("second".into()));
        assert_eq!(stack.undo[1].payload, TestOp("fourth".into()));
    }

    #[test]
    fn undo_and_redo_round_trip_emits_typed_messages() {
        let clock = Clock::from((Instant::now(), 2_000));
        let mut app = undo_app(clock, 10, Duration::from_secs(5));

        app.world_mut().write_message(RecordUndo {
            label: "Remove A".into(),
            payload: TestOp("A".into()),
        });
        app.world_mut().write_message(RecordUndo {
            label: "Remove B".into(),
            payload: TestOp("B".into()),
        });
        app.update();

        app.world_mut()
            .write_message(UndoRequest::<TestOp>::default());
        app.update();

        let undone: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<UndoApplied<TestOp>>>()
            .drain()
            .collect();
        assert_eq!(undone.len(), 1);
        assert_eq!(undone[0].entry.payload, TestOp("B".into()));
        assert_eq!(undone[0].entry.label, "Remove B");
        assert!(toast_of(&mut app).entry.is_none());

        app.world_mut()
            .write_message(RedoRequest::<TestOp>::default());
        app.update();

        let redone: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<RedoApplied<TestOp>>>()
            .drain()
            .collect();
        assert_eq!(redone.len(), 1);
        assert_eq!(redone[0].entry.payload, TestOp("B".into()));
        let stack = stack_of(&mut app);
        assert_eq!(stack.undo.len(), 2);
        assert!(stack.redo.is_empty());
    }

    #[test]
    fn toast_expires_via_clock_and_supports_dismiss_and_clear() {
        let clock = Clock::from((Instant::now(), 10_000));
        let mut app = undo_app(clock.clone(), 10, Duration::from_secs(4));

        app.world_mut().write_message(RecordUndo {
            label: "Deleted item".into(),
            payload: TestOp("item-1".into()),
        });
        app.update();

        let toast = toast_of(&mut app);
        assert_eq!(
            toast.entry.as_ref().map(|entry| entry.label.as_str()),
            Some("Deleted item")
        );
        assert_eq!(toast.expires_at, Some(14_000));

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(3)));
        app.update();
        assert!(toast_of(&mut app).entry.is_some());

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
        app.update();
        assert!(toast_of(&mut app).entry.is_none());
        assert_eq!(toast_of(&mut app).expires_at, None);

        app.world_mut().write_message(RecordUndo {
            label: "Deleted item 2".into(),
            payload: TestOp("item-2".into()),
        });
        app.update();
        assert!(toast_of(&mut app).entry.is_some());

        app.world_mut()
            .write_message(DismissUndoToast::<TestOp>::default());
        app.update();
        assert!(toast_of(&mut app).entry.is_none());

        app.world_mut()
            .write_message(ClearUndo::<TestOp>::default());
        app.update();
        let stack = stack_of(&mut app);
        assert!(stack.undo.is_empty());
        assert!(stack.redo.is_empty());
    }
}
