use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::task::Waker;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use bevy_ecs::prelude::*;

use crate::Instant;

#[cfg(not(target_arch = "wasm32"))]
const COALESCE_WINDOW: Duration = Duration::from_millis(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Slot {
    Deadline,
    Debounce,
    Retry,
    Throttle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key {
    pub(crate) entity: Entity,
    pub(crate) kind: TypeId,
    pub(crate) slot: Slot,
}

impl From<(Entity, TypeId, Slot)> for Key {
    fn from((entity, kind, slot): (Entity, TypeId, Slot)) -> Self {
        Self { entity, kind, slot }
    }
}

#[derive(Component, Clone, Default)]
pub struct DeadlineScheduler(pub DeadlineSchedulerHandle);

#[derive(Resource, Clone, Copy)]
pub(crate) struct DeadlineSchedulerIndex(pub(crate) Entity);

impl Deref for DeadlineScheduler {
    type Target = DeadlineSchedulerHandle;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Default)]
pub struct DeadlineSchedulerHandle(Arc<WakeHandle>);

impl From<&DeadlineSchedulerHandle> for usize {
    fn from(handle: &DeadlineSchedulerHandle) -> Self {
        handle
            .0
            .shared
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .owners
            .len()
    }
}

impl From<&DeadlineSchedulerHandle> for Option<Instant> {
    fn from(handle: &DeadlineSchedulerHandle) -> Self {
        handle
            .0
            .shared
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .deadlines
            .keys()
            .next()
            .copied()
    }
}

impl From<&DeadlineSchedulerHandle> for bool {
    fn from(handle: &DeadlineSchedulerHandle) -> Self {
        handle
            .0
            .shared
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .waker
            .is_some()
    }
}

pub(crate) struct ScheduleUpdate;

impl From<(&DeadlineSchedulerHandle, Option<Waker>, bool)> for ScheduleUpdate {
    fn from(
        (handle, waker, allow_worker): (&DeadlineSchedulerHandle, Option<Waker>, bool),
    ) -> Self {
        let (mutex, wake) = &*handle.0.shared;
        let mut state = mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.waker = waker;
        let has_work = state.waker.is_some() && !state.deadlines.is_empty();
        if has_work {
            wake.notify_one();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if allow_worker && has_work && !state.stopped && state.worker.is_none() {
            let (pool, task) = WakeWorker(Arc::clone(&handle.0.shared)).into();
            state.pool = Some(pool);
            state.worker = Some(task);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = allow_worker;
        Self
    }
}

impl From<(&DeadlineSchedulerHandle, Key, Instant, bool)> for ScheduleUpdate {
    fn from(
        (handle, key, at, allow_worker): (&DeadlineSchedulerHandle, Key, Instant, bool),
    ) -> Self {
        let (mutex, wake) = &*handle.0.shared;
        let mut state = mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.stopped || state.owners.get(&key) == Some(&at) {
            return Self;
        }
        let earliest = state.deadlines.keys().next().copied();
        if let Some(previous) = state.owners.remove(&key)
            && let Some(entries) = state.deadlines.get_mut(&previous)
        {
            entries.remove(&key);
            if entries.is_empty() {
                state.deadlines.remove(&previous);
            }
        }
        state.deadlines.entry(at).or_default().insert(key);
        state.owners.insert(key, at);
        if earliest.is_none_or(|earliest| at < earliest) {
            wake.notify_one();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if allow_worker && state.waker.is_some() && state.worker.is_none() {
            let (pool, task) = WakeWorker(Arc::clone(&handle.0.shared)).into();
            state.pool = Some(pool);
            state.worker = Some(task);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = allow_worker;
        Self
    }
}

impl From<(&DeadlineSchedulerHandle, Key)> for ScheduleUpdate {
    fn from((handle, key): (&DeadlineSchedulerHandle, Key)) -> Self {
        let (state, wake) = &*handle.0.shared;
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let earliest = state.deadlines.keys().next().copied();
        if let Some(previous) = state.owners.remove(&key)
            && let Some(entries) = state.deadlines.get_mut(&previous)
        {
            entries.remove(&key);
            if entries.is_empty() {
                state.deadlines.remove(&previous);
            }
        }
        if state.deadlines.keys().next().copied() != earliest {
            wake.notify_one();
        }
        Self
    }
}

#[derive(Default)]
struct WakeHandle {
    shared: Arc<(Mutex<ScheduleState>, Condvar)>,
}

#[derive(Default)]
struct ScheduleState {
    deadlines: BTreeMap<Instant, BTreeSet<Key>>,
    owners: HashMap<Key, Instant>,
    waker: Option<Waker>,
    #[cfg(not(target_arch = "wasm32"))]
    pool: Option<bevy_tasks::TaskPool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<bevy_tasks::Task<()>>,
    stopped: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct WakeWorker(Arc<(Mutex<ScheduleState>, Condvar)>);

#[cfg(not(target_arch = "wasm32"))]
impl From<WakeWorker> for (bevy_tasks::TaskPool, bevy_tasks::Task<()>) {
    fn from(worker: WakeWorker) -> Self {
        let pool = bevy_tasks::TaskPoolBuilder::new()
            .num_threads(1)
            .thread_name("vmux-time-wake".to_string())
            .build();
        let task = pool.spawn(async move {
            let (mutex, wake) = &*worker.0;
            let mut state = mutex
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                if state.stopped {
                    return;
                }
                if state.waker.is_none() {
                    state = wake
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    continue;
                }
                let Some(deadline) = state.deadlines.keys().next().copied() else {
                    state = wake
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    continue;
                };
                let wake_at = deadline.checked_add(COALESCE_WINDOW).unwrap_or(deadline);
                let delay = wake_at.saturating_duration_since(Instant::now());
                if !delay.is_zero() {
                    let (next, timeout) = wake
                        .wait_timeout(state, delay)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    state = next;
                    if state.stopped {
                        return;
                    }
                    if state.waker.is_none()
                        || !timeout.timed_out()
                        || state.deadlines.keys().next().copied() != Some(deadline)
                    {
                        continue;
                    }
                }
                let now = Instant::now();
                let mut fired = false;
                while state
                    .deadlines
                    .first_key_value()
                    .is_some_and(|(at, _)| *at <= now)
                {
                    let Some((at, keys)) = state.deadlines.pop_first() else {
                        break;
                    };
                    fired = true;
                    for key in keys {
                        if state.owners.get(&key) == Some(&at) {
                            state.owners.remove(&key);
                        }
                    }
                }
                if !fired {
                    continue;
                }
                let waker = state.waker.clone();
                drop(state);
                if let Some(waker) = waker {
                    let _ = catch_unwind(AssertUnwindSafe(|| waker.wake()));
                }
                state = mutex
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        });
        (pool, task)
    }
}

impl Drop for WakeHandle {
    fn drop(&mut self) {
        let (mutex, wake) = &*self.shared;
        #[cfg(not(target_arch = "wasm32"))]
        let (worker, pool) = {
            let mut state = mutex
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.stopped = true;
            state.deadlines.clear();
            state.owners.clear();
            state.waker = None;
            (state.worker.take(), state.pool.take())
        };
        #[cfg(target_arch = "wasm32")]
        {
            let mut state = mutex
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.stopped = true;
            state.deadlines.clear();
            state.owners.clear();
            state.waker = None;
        }
        wake.notify_all();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = worker {
            bevy_tasks::block_on(worker);
        }
        #[cfg(not(target_arch = "wasm32"))]
        drop(pool);
    }
}
