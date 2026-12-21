use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::component::Component;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use vmux_api::session::RemoteEvent;
use vmux_ecs::{JobWake, TokioRuntime, TokioRuntimePlugin};

use catalog::IoCatalogPlugin;
pub(crate) use catalog::{
    CreateChatJob, CreateChatReceipt, OpenStreamJob, OpenStreamReceipt, ReadAgentsJob,
    ReadAgentsReceipt, ReadSessionsJob, ReadSessionsReceipt, ReadStreamEventJob,
    ReadStreamEventReceipt, ReadUpgradedCredentialJob, ReadUpgradedCredentialReceipt,
    UpgradedPairCredentials,
};
use commands::IoCommandsPlugin;
pub(crate) use commands::{
    ApproveCallJob, ApproveCallReceipt, CancelChatJob, CancelChatReceipt, SelectRemoteModelJob,
    SelectRemoteModelReceipt, SendPromptJob, SendPromptReceipt, SetRemoteEffortJob,
    SetRemoteEffortReceipt,
};
use queries::IoQueriesPlugin;
pub(crate) use queries::{
    ReadMediaJob, ReadMediaReceipt, ReadModelsJob, ReadModelsReceipt, ReadTeamJob, ReadTeamReceipt,
};
use quic::Subscription;
pub(crate) use quic::{Endpoint, QuicSession};
pub(crate) use rpc::ApiError;
use rpc::QuicRpc;
use transport::IoTransportPlugin;
pub(crate) use transport::{
    CloseConnectionJob, CloseConnectionReceipt, LoadCredentialsJob, LoadCredentialsReceipt,
    OpenConnectionJob, OpenConnectionReceipt, PersistCredentialsJob, PersistCredentialsReceipt,
    RemoveCredentialsJob, RemoveCredentialsReceipt, ResetConnectionJob, ResetConnectionReceipt,
};

mod catalog;
mod commands;
mod queries;
mod quic;
mod rpc;
mod transport;

pub struct RemoteClientIoPlugin;

impl BevyPlugin for RemoteClientIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            TokioRuntimePlugin::default(),
            IoTransportPlugin,
            IoCatalogPlugin,
            IoCommandsPlugin,
            IoQueriesPlugin,
        ));
    }
}

#[derive(Clone)]
pub(crate) struct ConnectionHandle {
    #[cfg(test)]
    id: u64,
    session: Option<QuicSession>,
}

impl ConnectionHandle {
    pub(crate) fn live(session: QuicSession) -> Self {
        Self {
            #[cfg(test)]
            id: 0,
            session: Some(session),
        }
    }

    #[cfg(test)]
    pub(crate) fn fake(id: u64) -> Self {
        Self { id, session: None }
    }

    #[cfg(test)]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn seal(&self) {
        if let Some(session) = &self.session {
            session.seal();
        }
    }

    fn require_session(&self) -> Result<QuicSession, ApiError> {
        self.session
            .clone()
            .ok_or_else(|| ApiError::Message("connection handle is closed".to_string()))
    }

    fn require_rpc(&self) -> Result<QuicRpc, ApiError> {
        self.require_session().map(QuicRpc)
    }
}

pub(crate) struct StreamHandle {
    subscription: Option<Subscription>,
}

impl StreamHandle {
    pub(crate) fn live(subscription: Subscription) -> Self {
        Self {
            subscription: Some(subscription),
        }
    }

    #[cfg(test)]
    pub(crate) fn fake() -> Self {
        Self { subscription: None }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(subscription) = &mut self.subscription {
            subscription.stop();
        }
    }

    pub(crate) fn cancel_stream(cancel: &StreamCancel) {
        cancel.canceled.store(true, Ordering::Release);
        cancel.notify.notify_waiters();
    }

    pub(crate) async fn wait_stream_cancel(cancel: &StreamCancel) {
        loop {
            let notified = cancel.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancel.canceled.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    pub(super) fn spawn_io<F, T>(
        runtime: &TokioRuntime,
        wake: Option<&JobWake>,
        future: F,
    ) -> JoinHandle<T>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let wake = wake.map(|wake| wake.0.clone());
        runtime.handle.spawn(async move {
            let output = future.await;
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        })
    }

    pub(super) fn spawn_blocking_io<F, T>(
        runtime: &TokioRuntime,
        wake: Option<&JobWake>,
        work: F,
    ) -> JoinHandle<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let wake = wake.map(|wake| wake.0.clone());
        runtime.handle.spawn_blocking(move || {
            let output = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        })
    }

    pub(super) fn poll_task<T>(task: &mut JoinHandle<T>) -> Poll<Option<T>> {
        if !task.is_finished() {
            return Poll::Pending;
        }
        let mut context = Context::from_waker(Waker::noop());
        match Pin::new(task).poll(&mut context) {
            Poll::Ready(Ok(value)) => Poll::Ready(Some(value)),
            Poll::Ready(Err(error)) if error.is_panic() => {
                std::panic::resume_unwind(error.into_panic())
            }
            Poll::Ready(Err(_)) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[derive(Component, Clone, Default)]
pub(crate) struct StreamCancel {
    canceled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

#[derive(Debug)]
pub(crate) enum StreamReadOutcome {
    Event(RemoteEvent),
    Malformed,
    Ended,
    Refused(ApiError),
    Canceled,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use std::time::{Duration, Instant};

    use bevy_app::{App, PreUpdate};
    use bevy_ecs::schedule::IntoScheduleConfigs;
    use vmux_ecs::JobWake;
    use vmux_transport::{ClientCredential, DeviceId};

    use super::*;
    use crate::client::credentials::Credentials;
    use crate::client::{CollectSet, SubmitSet};

    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn remote_client_io_runs_quic_sessions_outside_any_tokio_runtime() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        vmux_ui::i18n::Locale::from("en-US").make_current();

        let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.insert_resource(JobWake(Waker::from(wakes.clone())))
            .configure_sets(PreUpdate, (CollectSet, SubmitSet).chain())
            .add_plugins(RemoteClientIoPlugin);

        let credentials = Credentials {
            base_url: "https://127.0.0.1:0".to_string(),
            relay_token: "relay-1".to_string(),
            credential: Some(ClientCredential::Device("device-1".to_string())),
            client_id: DeviceId::new("phone-1"),
            fingerprint: "a".repeat(64),
            device: "mac-1".to_string(),
        };
        let open_entity = app
            .world_mut()
            .spawn(OpenConnectionJob { credentials })
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        let handle = loop {
            app.update();
            if let Some(receipt) = app.world().get::<OpenConnectionReceipt>(open_entity) {
                break receipt.0.clone().expect("open connection handle");
            }
            assert!(Instant::now() < deadline, "open connection timed out");
            std::thread::sleep(Duration::from_millis(5));
        };

        let wakes_before = wakes.0.load(Ordering::SeqCst);
        let sessions_entity = app.world_mut().spawn(ReadSessionsJob { handle }).id();
        let outcome = loop {
            app.update();
            if let Some(receipt) = app.world().get::<ReadSessionsReceipt>(sessions_entity) {
                break receipt.0.clone();
            }
            assert!(Instant::now() < deadline, "sessions request timed out");
            std::thread::sleep(Duration::from_millis(5));
        };

        assert!(matches!(outcome, Err(ApiError::Message(_))));
        assert!(wakes.0.load(Ordering::SeqCst) > wakes_before);
    }
}
