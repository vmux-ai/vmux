use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use zeroize::Zeroizing;

use crate::storage::keys::KeyWriteReceipt;

pub(crate) struct NativeCall<T: Send + 'static> {
    pub(crate) task: Option<Task<Result<T, String>>>,
    pub(crate) completed: Option<Result<T, String>>,
    pub(crate) wake: Option<Waker>,
}

impl<T: Send + 'static, F: FnOnce() -> Result<T, String> + Send + 'static> From<(Option<Waker>, F)>
    for NativeCall<T>
{
    fn from((wake, call): (Option<Waker>, F)) -> Self {
        let mut task = IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
            match panic::catch_unwind(AssertUnwindSafe(call)) {
                Ok(result) => result,
                Err(_) => Err("Vault native key worker failed".to_string()),
            }
        });
        let mut completed = None;
        if let Some(wake) = wake.as_ref() {
            let mut context = Context::from_waker(wake);
            if let Poll::Ready(result) = Pin::new(&mut task).poll(&mut context) {
                completed = Some(result);
                wake.wake_by_ref();
            }
        }
        let task = if completed.is_some() {
            None
        } else {
            Some(task)
        };
        Self {
            task,
            completed,
            wake,
        }
    }
}

impl<T: Send + 'static> Drop for NativeCall<T> {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            let _ = future::block_on(task);
        }
    }
}

#[derive(Component)]
pub(crate) struct ReadTask(pub(crate) NativeCall<Zeroizing<Vec<u8>>>);

#[derive(Component)]
pub(crate) struct ObserveTask(pub(crate) NativeCall<Option<Zeroizing<Vec<u8>>>>);

#[derive(Component)]
pub(crate) struct GenerateTask(pub(crate) NativeCall<Zeroizing<Vec<u8>>>);

#[derive(Component)]
pub(crate) struct StoreTask(pub(crate) NativeCall<KeyWriteReceipt>);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::key::NativeCallPoll;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, mpsc};
    use std::task::Wake;
    use std::time::{Duration, Instant};

    struct SignalWake {
        wakes: AtomicUsize,
        state: Mutex<usize>,
        changed: Condvar,
    }

    impl SignalWake {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                wakes: AtomicUsize::new(0),
                state: Mutex::new(0),
                changed: Condvar::new(),
            })
        }

        fn wait_for(&self, target: usize, timeout: Duration) -> bool {
            let mut count = self.state.lock().unwrap();
            let deadline = Instant::now() + timeout;
            while *count < target {
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let (next, result) = self.changed.wait_timeout(count, remaining).unwrap();
                count = next;
                if result.timed_out() {
                    break;
                }
            }
            *count >= target
        }
    }

    impl Wake for SignalWake {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            let mut count = self.state.lock().unwrap();
            self.wakes.fetch_add(1, Ordering::SeqCst);
            *count += 1;
            self.changed.notify_all();
        }
    }

    #[test]
    fn pending_poll_preserves_waker_and_wakes_only_after_output_is_ready() {
        let signal = SignalWake::new();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut call = NativeCall::from((Some(Waker::from(signal.clone())), move || {
            let _ = entered_tx.send(());
            release_rx.recv().map_err(|error| error.to_string())?;
            Ok(42u32)
        }));

        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(Option::<Result<u32, String>>::from(NativeCallPoll(&mut call)).is_none());
        assert_eq!(signal.wakes.load(Ordering::SeqCst), 0);

        release_tx.send(()).unwrap();
        assert!(signal.wait_for(1, Duration::from_secs(3)));
        assert_eq!(Option::from(NativeCallPoll(&mut call)), Some(Ok(42)));
    }
}
