use std::future::Future;
use std::panic;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::component::Component;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use vmux_api::session::RemoteEvent;
use vmux_ecs::{AsyncRuntime, AsyncRuntimePlugin, JobWake};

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
use credentials::CredentialsIoPlugin;
pub(crate) use credentials::{
    LoadCredentialsJob, LoadCredentialsReceipt, PersistCredentialsJob, PersistCredentialsReceipt,
    RemoveCredentialsJob, RemoveCredentialsReceipt,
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
    CloseConnectionJob, CloseConnectionReceipt, OpenConnectionJob, OpenConnectionReceipt,
    ResetConnectionJob, ResetConnectionReceipt,
};

mod catalog;
mod commands;
mod credentials;
mod queries;
mod quic;
mod rpc;
mod transport;

pub struct RemoteClientIoPlugin;

impl BevyPlugin for RemoteClientIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncRuntimePlugin::default(),
            CredentialsIoPlugin,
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
        runtime: &AsyncRuntime,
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
        runtime: &AsyncRuntime,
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
            Poll::Ready(Err(error)) if error.is_panic() => panic::resume_unwind(error.into_panic()),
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
    use std::time::Duration;

    use bevy_app::{App, PreUpdate};
    use bevy_ecs::schedule::IntoScheduleConfigs;
    use tokio::runtime::Handle;
    use vmux_test::{Driver, JobWake as TestJobWake};
    use vmux_transport::{ClientCredential, DeviceId};
    use vmux_ui::i18n::Locale;

    use super::*;
    use crate::client::credentials::Credentials;
    use crate::client::{CollectSet, SubmitSet};

    #[test]
    fn remote_client_io_runs_quic_sessions_outside_any_tokio_runtime() {
        assert!(Handle::try_current().is_err());
        Locale::from("en-US").make_current();

        let (wake, wakes) = TestJobWake::channel(16);
        let mut app = App::new();
        app.insert_resource(wake)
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
        Driver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<OpenConnectionReceipt>(open_entity).is_some()
            })
            .expect("open connection timed out");
        let handle = app
            .world()
            .get::<OpenConnectionReceipt>(open_entity)
            .unwrap()
            .0
            .clone()
            .expect("open connection handle");

        let _ = wakes.try_iter().count();
        let sessions_entity = app.world_mut().spawn(ReadSessionsJob { handle }).id();
        Driver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<ReadSessionsReceipt>(sessions_entity).is_some()
            })
            .expect("sessions request timed out");
        let outcome = app
            .world()
            .get::<ReadSessionsReceipt>(sessions_entity)
            .unwrap()
            .0
            .clone();

        assert!(matches!(outcome, Err(ApiError::Message(_))));
        assert!(wakes.try_recv().is_ok());
    }
}
