use std::error::Error;
use std::fmt;
use std::mem;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Waker;
use std::thread;

use bevy_ecs::prelude::Resource;

type Work = Box<dyn FnOnce() + Send + 'static>;

#[derive(Clone, Default)]
pub struct CancelToken(Option<Arc<AtomicBool>>);

impl CancelToken {
    pub fn none() -> Self {
        Self(None)
    }

    pub fn is_canceled(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|canceled| canceled.load(Ordering::Acquire))
    }

    pub fn checker(&self) -> impl Fn() -> bool + Send + Sync + Clone + 'static {
        let token = self.clone();
        move || token.is_canceled()
    }
}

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
        self.try_spawn_with_cancel(lane, wake, move |_| run())
    }

    pub fn try_spawn_with_cancel<T: Send + 'static>(
        &self,
        lane: Lane,
        wake: Option<Waker>,
        run: impl FnOnce(CancelToken) -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        match lane {
            Lane::Short => self.short.try_spawn_with_cancel(wake, run),
            Lane::Long => self.long.try_spawn_with_cancel(wake, run),
            Lane::Process => self.process.try_spawn_with_cancel(wake, run),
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
        self.process.try_spawn(wake, run)
    }

    pub fn spawn_process_with_cancel<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce(CancelToken) -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        self.process.try_spawn_with_cancel(wake, run)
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
            let (receiver, capacity_wake) = (Arc::clone(&receiver), Arc::clone(&capacity_wake));
            let spawned = thread::Builder::new()
                .name(format!("{name}-{index}"))
                .spawn(move || {
                    while let Some(work) = receiver.lock().ok().and_then(|rx| rx.recv().ok()) {
                        let waiters = capacity_wake
                            .waiters
                            .lock()
                            .ok()
                            .map(|mut guard| mem::take(&mut *guard))
                            .unwrap_or_default();
                        for wake in waiters {
                            drop(CompletionWake(Some(wake)));
                        }
                        work();
                    }
                });
            if spawned.is_ok() {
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
        BlockingTask::try_from((self, wake, move |_| run(), false)).ok()
    }

    pub fn try_spawn<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        BlockingTask::try_from((self, wake, move |_| run(), true))
    }

    pub fn try_spawn_with_cancel<T: Send + 'static>(
        &self,
        wake: Option<Waker>,
        run: impl FnOnce(CancelToken) -> T + Send + 'static,
    ) -> Result<BlockingTask<T>, SpawnError> {
        BlockingTask::try_from((self, wake, run, true))
    }
}

#[derive(Default)]
struct CapacityWake {
    waiters: Mutex<Vec<Waker>>,
}

impl<T, F> TryFrom<(&BlockingPool, Option<Waker>, F, bool)> for BlockingTask<T>
where
    T: Send + 'static,
    F: FnOnce(CancelToken) -> T + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (pool, wake, run, notify_on_full): (&BlockingPool, Option<Waker>, F, bool),
    ) -> Result<Self, SpawnError> {
        let sender = pool.sender.as_ref().ok_or(SpawnError::Unavailable)?;
        let retry_wake = notify_on_full.then(|| wake.clone()).flatten();
        let (output, receiver) = mpsc::sync_channel(1);
        let canceled = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let (worker_canceled, worker_finished) = (Arc::clone(&canceled), Arc::clone(&finished));
        let work: Work = Box::new(move || {
            let _completion = TaskCompletion {
                finished: worker_finished,
                wake: CompletionWake(wake),
            };
            if worker_canceled.load(Ordering::Acquire) {
                drop(run);
                return;
            }
            let token = CancelToken(Some(Arc::clone(&worker_canceled)));
            let result = catch_unwind(AssertUnwindSafe(move || run(token)));
            if !worker_canceled.load(Ordering::Acquire) {
                let _ = output.send(result);
            }
        });
        let result = {
            let mut waiters = pool
                .capacity_wake
                .waiters
                .lock()
                .map_err(|_| SpawnError::Unavailable)?;
            let result = sender.try_send(work);
            if matches!(&result, Err(mpsc::TrySendError::Full(_)))
                && let Some(waker) = retry_wake
            {
                let mut registered = false;
                for current in &*waiters {
                    if current.will_wake(&waker) {
                        registered = true;
                        break;
                    }
                }
                if !registered {
                    waiters.push(waker);
                }
            }
            result
        };
        match result {
            Ok(()) => Ok(Self {
                guard: BlockingTaskGuard {
                    receiver: Mutex::new(receiver),
                    canceled,
                },
                finished,
            }),
            Err(mpsc::TrySendError::Full(_)) => Err(SpawnError::Full),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(SpawnError::Unavailable),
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

impl Error for SpawnError {}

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

struct BlockingTaskGuard<T> {
    receiver: Mutex<mpsc::Receiver<thread::Result<T>>>,
    canceled: Arc<AtomicBool>,
}

impl<T> Drop for BlockingTaskGuard<T> {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
        if let Ok(receiver) = self.receiver.get_mut() {
            let _ = receiver.try_recv();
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

    pub(crate) fn in_flight_flags(&self) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
        (Arc::clone(&self.guard.canceled), Arc::clone(&self.finished))
    }

    pub fn poll(&mut self) -> Option<thread::Result<T>> {
        self.guard.receiver.get_mut().ok()?.try_recv().ok()
    }

    pub fn cancel(&mut self) {
        self.guard.canceled.store(true, Ordering::Release);
        if let Ok(receiver) = self.guard.receiver.get_mut() {
            let _ = receiver.try_recv();
        }
    }
}

#[cfg(test)]
mod tests;
