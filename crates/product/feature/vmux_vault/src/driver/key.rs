use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use zeroize::Zeroizing;

use crate::storage::keys::KeyWriteReceipt;

pub(crate) struct NativeCall<T: Send + 'static> {
    task: Option<Task<Result<T, String>>>,
    completed: Option<Result<T, String>>,
    wake: Option<Waker>,
}

impl<T: Send + 'static> NativeCall<T> {
    pub(crate) fn spawn(
        wake: Option<Waker>,
        call: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Self {
        let mut task = IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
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

    fn poll(&mut self) -> Option<Result<T, String>> {
        if let Some(result) = self.completed.take() {
            return Some(result);
        }
        let task = self.task.as_mut()?;
        let result = match self.wake.as_ref() {
            Some(wake) => {
                let mut context = Context::from_waker(wake);
                match Pin::new(task).poll(&mut context) {
                    Poll::Ready(result) => result,
                    Poll::Pending => return None,
                }
            }
            None => future::block_on(future::poll_once(task))?,
        };
        self.task = None;
        Some(result)
    }
}

pub(crate) fn poll_call<T: Send + 'static>(call: &mut NativeCall<T>) -> Option<Result<T, String>> {
    call.poll()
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
        let mut call = NativeCall::spawn(Some(Waker::from(signal.clone())), move || {
            let _ = entered_tx.send(());
            release_rx.recv().map_err(|error| error.to_string())?;
            Ok(42u32)
        });

        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(poll_call(&mut call).is_none());
        assert_eq!(signal.wakes.load(Ordering::SeqCst), 0);

        release_tx.send(()).unwrap();
        assert!(signal.wait_for(1, Duration::from_secs(3)));
        assert_eq!(poll_call(&mut call), Some(Ok(42)));
    }
}
