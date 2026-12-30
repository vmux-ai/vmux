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

#[derive(Component)]
pub struct AsyncTaskHandle(pub Option<JoinHandle<()>>);

impl Drop for AsyncTaskHandle {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

impl From<JoinHandle<()>> for AsyncTaskHandle {
    fn from(handle: JoinHandle<()>) -> Self {
        Self(Some(handle))
    }
}

impl TryFrom<&mut AsyncTaskHandle> for AsyncTaskOutcome {
    type Error = ();

    fn try_from(task: &mut AsyncTaskHandle) -> Result<Self, Self::Error> {
        if !task.0.as_ref().is_some_and(JoinHandle::is_finished) {
            return Err(());
        }
        Self::try_from((task, Waker::noop()))
    }
}

impl TryFrom<(&mut AsyncTaskHandle, &Waker)> for AsyncTaskOutcome {
    type Error = ();

    fn try_from((task, waker): (&mut AsyncTaskHandle, &Waker)) -> Result<Self, Self::Error> {
        let handle = task.0.as_mut().ok_or(())?;
        let mut context = Context::from_waker(waker);
        let Poll::Ready(result) = Pin::new(handle).poll(&mut context) else {
            return Err(());
        };
        task.0.take();
        Ok(Self::from(result))
    }
}

impl Future for AsyncTaskHandle {
    type Output = Option<AsyncTaskOutcome>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(handle) = self.0.as_mut() else {
            return Poll::Ready(None);
        };
        match Pin::new(handle).poll(context) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(result) => {
                self.0.take();
                Poll::Ready(Some(AsyncTaskOutcome::from(result)))
            }
        }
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
            if let Ok(outcome) = AsyncTaskOutcome::try_from(&mut *task) {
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
            .spawn(AsyncTaskHandle::from(runtime.spawn(async move {
                let _notice = DropNotice(dropped_tx);
                started_tx.send(()).unwrap();
                future::pending::<()>().await;
            })))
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
        let mut completed = AsyncTaskHandle::from(runtime.spawn(async {}));
        assert_eq!(wait_outcome(&mut completed), AsyncTaskOutcome::Completed);
        assert!(completed.0.as_ref().is_none_or(JoinHandle::is_finished));
        assert_eq!(AsyncTaskOutcome::try_from(&mut completed).ok(), None);

        let mut panicked = AsyncTaskHandle::from(runtime.spawn(async {
            panic!("async worker panic");
        }));
        assert_eq!(wait_outcome(&mut panicked), AsyncTaskOutcome::Panicked);

        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let mut canceled = AsyncTaskHandle::from(runtime.spawn(async move {
            started_tx.send(()).unwrap();
            future::pending::<()>().await;
        }));
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        if let Some(handle) = &canceled.0 {
            handle.abort();
        }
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
        assert_eq!(AsyncTaskOutcome::try_from((&mut task, &waker)).ok(), None);
        release_tx.send(()).unwrap();
        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            AsyncTaskOutcome::try_from((&mut task, &waker)).ok(),
            Some(AsyncTaskOutcome::Completed)
        );
        assert_eq!(AsyncTaskOutcome::try_from((&mut task, &waker)).ok(), None);
    }

    #[test]
    fn join_awaits_task_completion_and_cancellation_once() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let mut completed = AsyncTaskHandle::from(runtime.spawn(async {}));
        assert_eq!(
            runtime.block_on(&mut completed),
            Some(AsyncTaskOutcome::Completed)
        );
        assert_eq!(runtime.block_on(&mut completed), None);

        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (dropped_tx, dropped_rx) = mpsc::sync_channel(1);
        let mut canceled = AsyncTaskHandle::from(runtime.spawn(async move {
            let _notice = DropNotice(dropped_tx);
            started_tx.send(()).unwrap();
            future::pending::<()>().await;
        }));
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        if let Some(handle) = &canceled.0 {
            handle.abort();
        }
        assert_eq!(
            runtime.block_on(&mut canceled),
            Some(AsyncTaskOutcome::Canceled)
        );
        dropped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(runtime.block_on(&mut canceled), None);
    }
}
