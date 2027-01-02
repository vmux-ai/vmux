use std::future::Future;
use std::marker::PhantomData;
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
pub(crate) use quic::{Endpoint, QuicSession};
pub(crate) use rpc::ApiError;
use rpc::QuicRpc;
use stream::Subscription;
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
mod stream;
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

#[cfg(test)]
impl ConnectionHandle {
    pub(crate) fn fake(id: u64) -> Self {
        Self { id, session: None }
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }
}

impl From<QuicSession> for ConnectionHandle {
    fn from(session: QuicSession) -> Self {
        Self {
            #[cfg(test)]
            id: 0,
            session: Some(session),
        }
    }
}

impl From<&ConnectionHandle> for bool {
    fn from(handle: &ConnectionHandle) -> Self {
        if let Some(session) = &handle.session {
            return Self::from(session);
        }
        false
    }
}

impl TryFrom<&ConnectionHandle> for QuicSession {
    type Error = ApiError;

    fn try_from(handle: &ConnectionHandle) -> Result<Self, Self::Error> {
        handle
            .session
            .clone()
            .ok_or_else(|| ApiError::Message("connection handle is closed".to_string()))
    }
}

impl TryFrom<&ConnectionHandle> for QuicRpc {
    type Error = ApiError;

    fn try_from(handle: &ConnectionHandle) -> Result<Self, Self::Error> {
        QuicSession::try_from(handle).map(Self)
    }
}

pub(crate) struct StreamHandle {
    subscription: Option<Subscription>,
}

#[cfg(test)]
impl StreamHandle {
    pub(crate) fn fake() -> Self {
        Self { subscription: None }
    }
}

impl From<Subscription> for StreamHandle {
    fn from(subscription: Subscription) -> Self {
        Self {
            subscription: Some(subscription),
        }
    }
}

impl From<&mut StreamHandle> for bool {
    fn from(handle: &mut StreamHandle) -> Self {
        if let Some(subscription) = &mut handle.subscription {
            return Self::from(subscription);
        }
        false
    }
}

#[derive(Component)]
pub(super) struct PendingIoTask<J: Send + Sync + 'static, T: Send + 'static> {
    task: JoinHandle<T>,
    _job: PhantomData<fn() -> J>,
}

impl<J, F, T> From<(&AsyncRuntime, Option<&JobWake>, F)> for PendingIoTask<J, T>
where
    J: Send + Sync + 'static,
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    fn from((runtime, wake, future): (&AsyncRuntime, Option<&JobWake>, F)) -> Self {
        let wake = wake.map(|wake| wake.0.clone());
        let task = runtime.handle.spawn(async move {
            let output = future.await;
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        });
        Self {
            task,
            _job: PhantomData,
        }
    }
}

impl<J, F, T> From<(Option<&JobWake>, &AsyncRuntime, F)> for PendingIoTask<J, T>
where
    J: Send + Sync + 'static,
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    fn from((wake, runtime, work): (Option<&JobWake>, &AsyncRuntime, F)) -> Self {
        let wake = wake.map(|wake| wake.0.clone());
        let task = runtime.handle.spawn_blocking(move || {
            let output = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        });
        Self {
            task,
            _job: PhantomData,
        }
    }
}

impl<J: Send + Sync + 'static, T: Send + 'static> Iterator for PendingIoTask<J, T> {
    type Item = Option<T>;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.task.is_finished() {
            return None;
        }
        let mut context = Context::from_waker(Waker::noop());
        match Pin::new(&mut self.task).poll(&mut context) {
            Poll::Ready(Ok(value)) => Some(Some(value)),
            Poll::Ready(Err(error)) if error.is_panic() => panic::resume_unwind(error.into_panic()),
            Poll::Ready(Err(_)) => Some(None),
            Poll::Pending => None,
        }
    }
}

#[derive(Component, Clone, Default)]
pub(crate) struct StreamCancel {
    canceled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl From<&StreamCancel> for bool {
    fn from(cancel: &StreamCancel) -> Self {
        let was_canceled = cancel.canceled.swap(true, Ordering::AcqRel);
        cancel.notify.notify_waiters();
        !was_canceled
    }
}

pub(crate) type StreamCancelFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

impl<'a> From<&'a StreamCancel> for StreamCancelFuture<'a> {
    fn from(cancel: &'a StreamCancel) -> Self {
        Box::pin(async move {
            loop {
                let notified = cancel.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if cancel.canceled.load(Ordering::Acquire) {
                    return;
                }
                notified.await;
            }
        })
    }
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
    use vmux_ui::i18n::{CurrentLocale, Locale};

    use super::*;
    use crate::client::credentials::Credentials;
    use crate::client::{CollectSet, SubmitSet};

    #[test]
    fn remote_client_io_runs_quic_sessions_outside_any_tokio_runtime() {
        assert!(Handle::try_current().is_err());
        let _ = CurrentLocale::from(&Locale::from("en-US"));

        let (wake, wakes) = TestJobWake::channel(16);
        let mut app = App::new();
        app.insert_resource(wake)
            .configure_sets(PreUpdate, (CollectSet, SubmitSet).chain())
            .add_plugins(RemoteClientIoPlugin);

        let credentials = Credentials {
            base_url: "https://127.0.0.1:0".to_string(),
            relay_token: "relay-1".to_string(),
            credential: Some(ClientCredential::Device("device-1".to_string())),
            client_id: DeviceId::from("phone-1"),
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
