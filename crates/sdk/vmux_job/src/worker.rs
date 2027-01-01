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

impl From<&CancelToken> for bool {
    fn from(token: &CancelToken) -> Self {
        token
            .0
            .as_ref()
            .is_some_and(|canceled| canceled.load(Ordering::Acquire))
    }
}

impl From<&&CancelToken> for bool {
    fn from(token: &&CancelToken) -> Self {
        Self::from(*token)
    }
}

pub struct WorkerPools {
    pub short: WorkerPool,
    pub long: WorkerPool,
    pub process: WorkerPool,
}

impl Default for WorkerPools {
    fn default() -> Self {
        Self {
            short: WorkerPool::from(("vmux-blocking-short", 4, 64)),
            long: WorkerPool::from(("vmux-blocking-long", 2, 16)),
            process: WorkerPool::from(("vmux-blocking-process", 2, 16)),
        }
    }
}

impl<T, F> TryFrom<(&WorkerPools, Lane, Option<Waker>, F)> for WorkerTask<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (pools, lane, wake, run): (&WorkerPools, Lane, Option<Waker>, F),
    ) -> Result<Self, Self::Error> {
        Self::try_from((pools, lane, wake, move |_| run(), true))
    }
}

impl<T, F> TryFrom<(&WorkerPools, Lane, Option<Waker>, F, bool)> for WorkerTask<T>
where
    T: Send + 'static,
    F: FnOnce(CancelToken) -> T + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (pools, lane, wake, run, notify_on_full): (&WorkerPools, Lane, Option<Waker>, F, bool),
    ) -> Result<Self, Self::Error> {
        let pool = match lane {
            Lane::Short => &pools.short,
            Lane::Long => &pools.long,
            Lane::Process => &pools.process,
        };
        Self::try_from((pool, wake, run, notify_on_full))
    }
}

#[derive(Resource, Default)]
pub struct WorkerRuntime(pub WorkerPools);

impl From<(WorkerPool, WorkerPool, WorkerPool)> for WorkerRuntime {
    fn from((short, long, process): (WorkerPool, WorkerPool, WorkerPool)) -> Self {
        Self(WorkerPools {
            short,
            long,
            process,
        })
    }
}

impl Deref for WorkerRuntime {
    type Target = WorkerPools;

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

pub struct WorkerPool {
    sender: Option<mpsc::SyncSender<Work>>,
    capacity_wake: Arc<CapacityWake>,
}

impl From<(&str, usize, usize)> for WorkerPool {
    fn from((name, workers, capacity): (&str, usize, usize)) -> Self {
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
}

impl<T, F> TryFrom<(&WorkerPool, Option<Waker>, F)> for WorkerTask<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    type Error = SpawnError;

    fn try_from((pool, wake, run): (&WorkerPool, Option<Waker>, F)) -> Result<Self, SpawnError> {
        Self::try_from((pool, wake, move |_| run(), true))
    }
}

#[derive(Default)]
struct CapacityWake {
    waiters: Mutex<Vec<Waker>>,
}

impl<T, F> TryFrom<(&WorkerPool, Option<Waker>, F, bool)> for WorkerTask<T>
where
    T: Send + 'static,
    F: FnOnce(CancelToken) -> T + Send + 'static,
{
    type Error = SpawnError;

    fn try_from(
        (pool, wake, run, notify_on_full): (&WorkerPool, Option<Waker>, F, bool),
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

pub(crate) struct BlockingTaskGuard<T> {
    receiver: Mutex<mpsc::Receiver<thread::Result<T>>>,
    pub(crate) canceled: Arc<AtomicBool>,
}

impl<T> Drop for BlockingTaskGuard<T> {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
        if let Ok(receiver) = self.receiver.get_mut() {
            let _ = receiver.try_recv();
        }
    }
}

pub struct WorkerTask<T> {
    pub(crate) guard: BlockingTaskGuard<T>,
    pub(crate) finished: Arc<AtomicBool>,
}

impl<T> From<&WorkerTask<T>> for bool {
    fn from(task: &WorkerTask<T>) -> Self {
        task.finished.load(Ordering::Acquire)
    }
}

impl<T> Iterator for WorkerTask<T> {
    type Item = thread::Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        self.guard.receiver.get_mut().ok()?.try_recv().ok()
    }
}

impl<T> From<&mut WorkerTask<T>> for () {
    fn from(task: &mut WorkerTask<T>) -> Self {
        task.guard.canceled.store(true, Ordering::Release);
        if let Ok(receiver) = task.guard.receiver.get_mut() {
            let _ = receiver.try_recv();
        }
    }
}

#[cfg(test)]
mod tests;
