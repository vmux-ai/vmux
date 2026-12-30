use std::fmt;
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Component, Resource};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::{JoinError, JoinHandle};

#[derive(Clone, Debug)]
struct OwnedAsyncRuntime(Option<Arc<Runtime>>);

impl Drop for OwnedAsyncRuntime {
    fn drop(&mut self) {
        let Some(runtime) = self.0.take() else {
            return;
        };
        if Handle::try_current().is_ok()
            && let Ok(runtime) = Arc::try_unwrap(runtime)
        {
            runtime.shutdown_background();
        }
    }
}

#[derive(Resource, Clone, Debug)]
pub struct AsyncRuntime {
    pub handle: Handle,
    _owned: OwnedAsyncRuntime,
}

impl AsyncRuntime {
    pub fn new() -> Self {
        if let Ok(handle) = Handle::try_current() {
            return Self::from_handle(handle);
        }
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build async runtime");
        let handle = runtime.handle().clone();
        Self {
            handle,
            _owned: OwnedAsyncRuntime(Some(Arc::new(runtime))),
        }
    }

    pub fn from_handle(handle: Handle) -> Self {
        Self {
            handle,
            _owned: OwnedAsyncRuntime(None),
        }
    }
}

impl Deref for AsyncRuntime {
    type Target = Handle;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

impl AsRef<Handle> for AsyncRuntime {
    fn as_ref(&self) -> &Handle {
        &self.handle
    }
}

impl Default for AsyncRuntime {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
pub struct AsyncRuntimePlugin {
    handle: Option<Handle>,
}

impl AsyncRuntimePlugin {
    pub fn with_handle(handle: Handle) -> Self {
        Self {
            handle: Some(handle),
        }
    }
}

impl Plugin for AsyncRuntimePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if let Some(handle) = &self.handle {
            app.insert_resource(AsyncRuntime::from_handle(handle.clone()));
            return;
        }
        if !app.world().contains_resource::<AsyncRuntime>() {
            app.insert_resource(AsyncRuntime::new());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncTaskOutcome {
    Completed,
    Canceled,
    Panicked,
}

impl From<Result<(), JoinError>> for AsyncTaskOutcome {
    fn from(result: Result<(), JoinError>) -> Self {
        match result {
            Ok(()) => Self::Completed,
            Err(error) if error.is_panic() => Self::Panicked,
            Err(_) => Self::Canceled,
        }
    }
}

impl fmt::Display for AsyncTaskOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Completed => formatter.write_str("async task completed"),
            Self::Canceled => formatter.write_str("async task canceled"),
            Self::Panicked => formatter.write_str("async task panicked"),
        }
    }
}

struct AbortHandle(Option<JoinHandle<()>>);

impl Drop for AbortHandle {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

#[derive(Component)]
pub struct AsyncTaskHandle(AbortHandle);

impl AsyncTaskHandle {
    pub fn spawn<F>(runtime: &Handle, future: F) -> Self
    where
        F: Future<Output = ()> + Send + 'static,
    {
        Self::from(runtime.spawn(future))
    }

    pub fn is_finished(&self) -> bool {
        self.0.0.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn abort(&self) {
        if let Some(handle) = &self.0.0 {
            handle.abort();
        }
    }

    pub fn take_outcome(&mut self) -> Option<AsyncTaskOutcome> {
        if !self.0.0.as_ref()?.is_finished() {
            return None;
        }
        self.poll_outcome(Waker::noop())
    }

    pub fn poll_outcome(&mut self, waker: &Waker) -> Option<AsyncTaskOutcome> {
        let handle = self.0.0.as_mut()?;
        let mut context = Context::from_waker(waker);
        let Poll::Ready(result) = Pin::new(handle).poll(&mut context) else {
            return None;
        };
        self.0.0.take();
        Some(AsyncTaskOutcome::from(result))
    }

    pub async fn join(&mut self) -> Option<AsyncTaskOutcome> {
        let result = self.0.0.as_mut()?.await;
        self.0.0.take();
        Some(AsyncTaskOutcome::from(result))
    }
}

impl From<JoinHandle<()>> for AsyncTaskHandle {
    fn from(handle: JoinHandle<()>) -> Self {
        Self(AbortHandle(Some(handle)))
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::sync::{Arc, mpsc};
    use std::task::Wake;
    use std::thread;
    use std::time::{Duration, Instant};

    use bevy_ecs::world::World;
    use tokio::runtime::Builder;

    use super::*;

    struct DropNotice(mpsc::SyncSender<()>);

    impl Drop for DropNotice {
        fn drop(&mut self) {
            let _ = self.0.try_send(());
        }
    }

    fn wait_outcome(task: &mut AsyncTaskHandle) -> AsyncTaskOutcome {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(outcome) = task.take_outcome() {
                return outcome;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn despawning_an_entity_aborts_its_async_task() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (dropped_tx, dropped_rx) = mpsc::sync_channel(1);
        let mut world = World::new();
        let entity = world
            .spawn(AsyncTaskHandle::spawn(runtime.handle(), async move {
                let _notice = DropNotice(dropped_tx);
                started_tx.send(()).unwrap();
                future::pending::<()>().await;
            }))
            .id();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        world.entity_mut(entity).despawn();
        dropped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    }

    #[test]
    fn take_outcome_distinguishes_completion_cancellation_and_panic() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let mut completed = AsyncTaskHandle::spawn(runtime.handle(), async {});
        assert_eq!(wait_outcome(&mut completed), AsyncTaskOutcome::Completed);
        assert!(completed.is_finished());
        assert_eq!(completed.take_outcome(), None);

        let mut panicked = AsyncTaskHandle::spawn(runtime.handle(), async {
            panic!("async worker panic");
        });
        assert_eq!(wait_outcome(&mut panicked), AsyncTaskOutcome::Panicked);

        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let mut canceled = AsyncTaskHandle::spawn(runtime.handle(), async move {
            started_tx.send(()).unwrap();
            future::pending::<()>().await;
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        canceled.abort();
        assert_eq!(wait_outcome(&mut canceled), AsyncTaskOutcome::Canceled);
    }

    struct WakeNotice(mpsc::SyncSender<()>);

    impl Wake for WakeNotice {
        fn wake(self: Arc<Self>) {
            let _ = self.0.try_send(());
        }

        fn wake_by_ref(self: &Arc<Self>) {
            let _ = self.0.try_send(());
        }
    }

    #[test]
    fn poll_outcome_registers_waker_and_reports_completion() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let (wake_tx, wake_rx) = mpsc::sync_channel(1);
        let waker = Waker::from(Arc::new(WakeNotice(wake_tx)));
        let mut task = AsyncTaskHandle::from(runtime.spawn_blocking(move || {
            release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }));
        assert_eq!(task.poll_outcome(&waker), None);
        release_tx.send(()).unwrap();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(task.poll_outcome(&waker), Some(AsyncTaskOutcome::Completed));
        assert_eq!(task.poll_outcome(&waker), None);
    }

    #[test]
    fn join_awaits_task_completion_and_cancellation_once() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let mut completed = AsyncTaskHandle::spawn(runtime.handle(), async {});
        assert_eq!(
            runtime.block_on(completed.join()),
            Some(AsyncTaskOutcome::Completed)
        );
        assert_eq!(runtime.block_on(completed.join()), None);

        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (dropped_tx, dropped_rx) = mpsc::sync_channel(1);
        let mut canceled = AsyncTaskHandle::spawn(runtime.handle(), async move {
            let _notice = DropNotice(dropped_tx);
            started_tx.send(()).unwrap();
            future::pending::<()>().await;
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        canceled.abort();
        assert_eq!(
            runtime.block_on(canceled.join()),
            Some(AsyncTaskOutcome::Canceled)
        );
        dropped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(runtime.block_on(canceled.join()), None);
    }
}
