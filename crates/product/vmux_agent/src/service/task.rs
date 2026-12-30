use std::future::Future;
use std::sync::Arc;
use std::task::{Wake as TaskWake, Waker};

use bevy_ecs::prelude::*;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use vmux_ecs::{AsyncTaskHandle, Uuid};
use vmux_transport::Wake;

#[derive(Component, Clone)]
pub(crate) struct Loan {
    pub executor: Handle,
    pub wake: Wake,
}

#[derive(Component, Clone)]
pub(crate) struct Accepted {
    pub owner: Entity,
    pub uuid: Uuid,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct Joined(pub Result<(), String>);

#[derive(Component)]
pub(crate) struct Output<T: Send + Sync + 'static>(oneshot::Receiver<T>);

#[derive(Bundle)]
pub(crate) struct RemoteBlockingTask<T: Send + Sync + 'static> {
    name: Name,
    output: Output<T>,
    task: AsyncTaskHandle,
    accepted: Accepted,
    loan: Loan,
    wake: CompletionWake,
}

impl<T, F> From<(&Loan, Accepted, F)> for RemoteBlockingTask<T>
where
    T: Send + Sync + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    fn from((loan, accepted, operation): (&Loan, Accepted, F)) -> Self {
        let (sender, receiver) = oneshot::channel();
        let task = loan.executor.spawn_blocking(move || {
            let result = operation();
            let _ = sender.send(result);
        });
        let notify = Waker::from(Arc::new(Notify(loan.wake.0.clone())));
        Self {
            name: Name::new("Remote blocking IO"),
            output: Output(receiver),
            task: AsyncTaskHandle::from(task),
            accepted,
            loan: loan.clone(),
            wake: CompletionWake(notify),
        }
    }
}

#[derive(Bundle)]
pub(crate) struct RemoteNativeTask<T: Send + Sync + 'static> {
    name: Name,
    output: Output<T>,
    task: AsyncTaskHandle,
    accepted: Accepted,
    loan: Loan,
    wake: CompletionWake,
}

impl<T, F> From<(&Loan, Accepted, F)> for RemoteNativeTask<T>
where
    T: Send + Sync + 'static,
    F: Future<Output = T> + Send + 'static,
{
    fn from((loan, accepted, future): (&Loan, Accepted, F)) -> Self {
        let (sender, receiver) = oneshot::channel();
        let task = loan.executor.spawn(async move {
            let result = future.await;
            let _ = sender.send(result);
        });
        let notify = Waker::from(Arc::new(Notify(loan.wake.0.clone())));
        Self {
            name: Name::new("Remote native IO"),
            output: Output(receiver),
            task: AsyncTaskHandle::from(task),
            accepted,
            loan: loan.clone(),
            wake: CompletionWake(notify),
        }
    }
}

pub(crate) struct JoinedResult<T>(pub(crate) Result<T, String>);

impl<T: Send + Sync + 'static> From<(&mut Output<T>, &Joined)> for JoinedResult<T> {
    fn from((output, joined): (&mut Output<T>, &Joined)) -> Self {
        let result = match &joined.0 {
            Err(error) => Err(error.clone()),
            Ok(()) => output.0.try_recv().map_err(|error| error.to_string()),
        };
        Self(result)
    }
}

#[derive(Component)]
pub(crate) struct CompletionWake(pub(crate) Waker);

struct Notify(mpsc::UnboundedSender<()>);

impl TaskWake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}
