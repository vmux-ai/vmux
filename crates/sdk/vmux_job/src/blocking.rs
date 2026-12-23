use std::cell::RefCell;
use std::fmt;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::task::Waker;

use bevy_ecs::prelude::Resource;

type Work = Box<dyn FnOnce() + Send + 'static>;

pub struct BlockingPools {
    short: BlockingPool,
    long: BlockingPool,
    process: BlockingPool,
}

impl Default for BlockingPools {
    fn default() -> Self {
        Self {
            short: BlockingPool::new("vmux-blocking-short", 4, 64),
            long: BlockingPool::new("vmux-blocking-long", 2, 16),
            process: BlockingPool::new("vmux-blocking-process", 2, 16),
        }
    }
}

impl BlockingPools {
    pub fn try_spawn<T: Send + 'static>(
        &self,
        lane: Lane,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        match lane {
            Lane::Short => self.short.try_spawn(wake, run),
            Lane::Long => self.long.try_spawn(wake, run),
            Lane::Process => self.process.try_spawn(wake, run),
        }
    }

    pub fn spawn<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Option<BlockingTask<T>> {
        self.short.spawn(wake, run)
    }

    pub fn spawn_long<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Option<BlockingTask<T>> {
        self.long.spawn(wake, run)
    }

    pub fn spawn_process<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        self.process.enqueue(wake, run, true)
    }
}

#[derive(Resource, Default)]
pub struct BlockingRuntime(pub BlockingPools);

impl BlockingRuntime {
    pub fn new(short: BlockingPool, long: BlockingPool, process: BlockingPool) -> Self {
        Self(BlockingPools {
            short,
            long,
            process,
        })
    }
}

impl Deref for BlockingRuntime {
    type Target = BlockingPools;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Short,
    Long,
    Process,
}

pub struct BlockingPool {
    sender: Option<mpsc::SyncSender<Work>>,
    capacity_wake: Arc<CapacityWake>,
}

impl BlockingPool {
    pub fn new(name: &str, workers: usize, capacity: usize) -> Self {
        let capacity_wake = Arc::new(CapacityWake::default());
        if cfg!(target_family = "wasm") || workers == 0 || capacity == 0 {
            return Self {
                sender: None,
                capacity_wake,
            };
        }
        let (sender, receiver) = mpsc::sync_channel::<Work>(capacity);
        let receiver = Arc::new(Mutex::new(receiver));
        let mut running = 0;
        for index in 0..workers {
            let receiver = Arc::clone(&receiver);
            let capacity_wake = Arc::clone(&capacity_wake);
            let name = format!("{name}-{index}");
            if std::thread::Builder::new()
                .name(name)
                .spawn(move || {
                    loop {
                        let work = {
                            let Ok(receiver) = receiver.lock() else {
                                return;
                            };
                            receiver.recv()
                        };
                        let Ok(work) = work else {
                            return;
                        };
                        capacity_wake.notify();
                        work();
                    }
                })
                .is_ok()
            {
                running += 1;
            }
        }
        Self {
            sender: (running > 0).then_some(sender),
            capacity_wake,
        }
    }

    pub fn spawn<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Option<BlockingTask<T>> {
        self.enqueue(wake, run, false).ok()
    }

    pub fn try_spawn<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        self.enqueue(wake, run, true)
    }

    fn enqueue<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
        notify_on_full: bool,
    ) -> Result<BlockingTask<T>, SpawnError> {
        let sender = self.sender.as_ref().ok_or(SpawnError::Unavailable)?;
        let retry_wake = if notify_on_full { wake.clone() } else { None };
        let state = Arc::new(Mutex::new(None));
        let output = Arc::clone(&state);
        let canceled = Arc::new(AtomicBool::new(false));
        let worker_canceled = Arc::clone(&canceled);
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let work = Box::new(move || {
            let completion = TaskCompletion {
                finished: worker_finished,
                wake: CompletionWake(wake),
            };
            if worker_canceled.load(Ordering::Acquire) {
                drop(run);
                return;
            }
            let previous = BlockingCancellation::replace_slot(Some(Arc::clone(&worker_canceled)));
            let scope = CancellationScope { previous };
            let result = catch_unwind(AssertUnwindSafe(run));
            drop(scope);
            match output.lock() {
                Ok(mut output) if !worker_canceled.load(Ordering::Acquire) => {
                    *output = Some(result);
                }
                _ => drop(result),
            }
            drop(completion);
        });
        self.capacity_wake.send(sender, work, retry_wake)?;
        Ok(BlockingTask {
            guard: BlockingTaskGuard { state, canceled },
            finished,
        })
    }
}

#[derive(Default)]
struct CapacityWake {
    waiters: Mutex<Vec<Waker>>,
}

impl CapacityWake {
    fn send(
        &self,
        sender: &mpsc::SyncSender<Work>,
        work: Work,
        mut wake: Option<Waker>,
    ) -> Result<(), SpawnError> {
        let result = {
            let mut waiters = self.waiters.lock().map_err(|_| SpawnError::Unavailable)?;
            let result = sender.try_send(work);
            if matches!(&result, Err(mpsc::TrySendError::Full(_)))
                && let Some(waker) = &wake
            {
                let mut registered = false;
                for current in &*waiters {
                    if current.will_wake(waker) {
                        registered = true;
                        break;
                    }
                }
                if !registered {
                    waiters.push(wake.take().unwrap());
                }
            }
            result
        };
        match result {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(SpawnError::Full),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(SpawnError::Unavailable),
        }
    }

    fn notify(&self) {
        let waiters = {
            let Ok(mut waiters) = self.waiters.lock() else {
                return;
            };
            std::mem::take(&mut *waiters)
        };
        for wake in waiters {
            drop(CompletionWake(Some(wake)));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnError {
    Full,
    Unavailable,
}

impl fmt::Display for SpawnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Full => "blocking worker queue is full",
            Self::Unavailable => "blocking worker pool is unavailable",
        })
    }
}

impl std::error::Error for SpawnError {}

struct CompletionWake(Option<Waker>);

impl Drop for CompletionWake {
    fn drop(&mut self) {
        if let Some(wake) = &self.0 {
            let _ = catch_unwind(AssertUnwindSafe(|| wake.wake_by_ref()));
        }
    }
}

struct TaskCompletion {
    finished: Arc<AtomicBool>,
    wake: CompletionWake,
}

impl Drop for TaskCompletion {
    fn drop(&mut self) {
        self.finished.store(true, Ordering::Release);
        drop(CompletionWake(self.wake.0.take()));
    }
}

pub struct BlockingCancellation;

impl BlockingCancellation {
    fn with_slot<R>(f: impl FnOnce(&mut Option<Arc<AtomicBool>>) -> R) -> R {
        thread_local! {
            static CANCELLATION: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
        }
        CANCELLATION.with(|current| f(&mut current.borrow_mut()))
    }

    fn replace_slot(next: Option<Arc<AtomicBool>>) -> Option<Arc<AtomicBool>> {
        Self::with_slot(|slot| match next {
            Some(value) => slot.replace(value),
            None => slot.take(),
        })
    }

    pub fn canceled() -> bool {
        let canceled = Self::with_slot(|current| {
            current
                .as_ref()
                .is_some_and(|canceled| canceled.load(Ordering::Acquire))
        });
        if !canceled {
            return false;
        }
        CancellationGroup::with_slot(|current| {
            current.as_ref().is_none_or(CancellationGroup::all_canceled)
        })
    }

    pub fn without<T>(run: impl FnOnce() -> T) -> T {
        let previous = Self::replace_slot(None);
        let scope = CancellationScope { previous };
        let output = run();
        drop(scope);
        output
    }
}

#[derive(Clone, Default)]
pub struct CancellationGroup(Arc<Mutex<Vec<Weak<AtomicBool>>>>);

impl CancellationGroup {
    fn with_slot<R>(f: impl FnOnce(&mut Option<CancellationGroup>) -> R) -> R {
        thread_local! {
            static CANCELLATION_GROUP: RefCell<Option<CancellationGroup>> =
                const { RefCell::new(None) };
        }
        CANCELLATION_GROUP.with(|current| f(&mut current.borrow_mut()))
    }

    pub fn join(&self) -> CancellationParticipant {
        let canceled = BlockingCancellation::with_slot(|current| current.clone());
        let (member, _keep_alive) = match canceled {
            Some(flag) => (Arc::downgrade(&flag), None),
            None => {
                let flag = Arc::new(AtomicBool::new(false));
                (Arc::downgrade(&flag), Some(flag))
            }
        };
        if let Ok(mut members) = self.0.lock() {
            members.push(member.clone());
        }
        CancellationParticipant {
            guard: ParticipantGuard {
                group: self.clone(),
                member: Some(member),
                _keep_alive,
            },
        }
    }

    fn all_canceled(&self) -> bool {
        let Ok(mut members) = self.0.lock() else {
            return true;
        };
        members.retain(|member| member.strong_count() > 0);
        members.iter().all(|member| {
            member
                .upgrade()
                .is_none_or(|canceled| canceled.load(Ordering::Acquire))
        })
    }
}

struct ParticipantGuard {
    group: CancellationGroup,
    member: Option<Weak<AtomicBool>>,
    _keep_alive: Option<Arc<AtomicBool>>,
}

impl Drop for ParticipantGuard {
    fn drop(&mut self) {
        let Some(member) = &self.member else {
            return;
        };
        if let Ok(mut members) = self.group.0.lock()
            && let Some(index) = members
                .iter()
                .position(|candidate| Weak::ptr_eq(candidate, member))
        {
            members.swap_remove(index);
        }
    }
}

pub struct CancellationParticipant {
    guard: ParticipantGuard,
}

impl CancellationParticipant {
    pub fn run<T>(&self, run: impl FnOnce() -> T) -> T {
        let previous =
            CancellationGroup::with_slot(|current| current.replace(self.guard.group.clone()));
        let scope = CancellationGroupScope { previous };
        let output = run();
        drop(scope);
        output
    }
}

struct CancellationGroupScope {
    previous: Option<CancellationGroup>,
}

impl Drop for CancellationGroupScope {
    fn drop(&mut self) {
        CancellationGroup::with_slot(|current| {
            *current = self.previous.take();
        });
    }
}

struct CancellationScope {
    previous: Option<Arc<AtomicBool>>,
}

impl Drop for CancellationScope {
    fn drop(&mut self) {
        BlockingCancellation::with_slot(|current| {
            *current = self.previous.take();
        });
    }
}

struct BlockingTaskGuard<T> {
    state: Arc<Mutex<Option<std::thread::Result<T>>>>,
    canceled: Arc<AtomicBool>,
}

impl<T> Drop for BlockingTaskGuard<T> {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
        if let Ok(mut state) = self.state.lock() {
            state.take();
        }
    }
}

pub struct BlockingTask<T> {
    guard: BlockingTaskGuard<T>,
    finished: Arc<AtomicBool>,
}

impl<T> BlockingTask<T> {
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    pub fn poll(&mut self) -> Option<std::thread::Result<T>> {
        self.guard.state.lock().ok()?.take()
    }

    pub fn cancel(&mut self) {
        self.guard.canceled.store(true, Ordering::Release);
        if let Ok(mut state) = self.guard.state.lock() {
            state.take();
        }
    }
}

#[cfg(test)]
mod tests;
