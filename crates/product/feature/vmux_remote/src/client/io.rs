use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::component::Component;
use bevy_tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use tokio::sync::Notify;
use vmux_api::session::RemoteEvent;

use crate::driver::quic::Subscription;
use crate::driver::remote::{Api, ApiError};
use catalog::IoCatalogPlugin;
pub(crate) use catalog::{
    CreateChatJob, CreateChatReceipt, OpenStreamJob, OpenStreamReceipt, ReadAgentsJob,
    ReadAgentsReceipt, ReadSessionsJob, ReadSessionsReceipt, ReadStreamEventJob,
    ReadStreamEventReceipt, ReadUpgradedCredentialJob, ReadUpgradedCredentialReceipt,
};
use commands::IoCommandsPlugin;
pub(crate) use commands::{
    ApproveCallJob, ApproveCallReceipt, CancelChatJob, CancelChatReceipt, ReadMediaJob,
    ReadMediaReceipt, ReadModelsJob, ReadModelsReceipt, ReadTeamJob, ReadTeamReceipt,
    SelectRemoteModelJob, SelectRemoteModelReceipt, SendPromptJob, SendPromptReceipt,
    SetRemoteEffortJob, SetRemoteEffortReceipt,
};
use transport::IoTransportPlugin;
pub(crate) use transport::{
    CloseConnectionJob, CloseConnectionReceipt, LoadCredentialsJob, LoadCredentialsReceipt,
    OpenConnectionJob, OpenConnectionReceipt, PersistCredentialsJob, PersistCredentialsReceipt,
    RemoveCredentialsJob, RemoveCredentialsReceipt, ResetConnectionJob, ResetConnectionReceipt,
};

mod catalog;
mod commands;
mod transport;

pub struct RemoteClientIoPlugin;

impl BevyPlugin for RemoteClientIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((IoTransportPlugin, IoCatalogPlugin, IoCommandsPlugin));
    }
}

#[derive(Clone)]
pub(crate) struct ConnectionHandle {
    #[cfg(test)]
    id: u64,
    api: Option<Api>,
}

impl ConnectionHandle {
    pub(crate) fn live(api: Api) -> Self {
        Self {
            #[cfg(test)]
            id: 0,
            api: Some(api),
        }
    }

    #[cfg(test)]
    pub(crate) fn fake(id: u64) -> Self {
        Self { id, api: None }
    }

    #[cfg(test)]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn seal(&self) {
        if let Some(api) = &self.api {
            api.seal();
        }
    }

    fn require_api(&self) -> Result<Api, ApiError> {
        self.api
            .clone()
            .ok_or_else(|| ApiError::Message("connection handle is closed".to_string()))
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
            crate::driver::quic::QuicApi::stop_subscription(subscription);
        }
    }

    pub(crate) fn cancel_stream(cancel: &StreamCancel) {
        cancel.canceled.store(true, Ordering::Release);
        cancel.notify.notify_waiters();
    }

    pub(crate) async fn wait_stream_cancel(cancel: &StreamCancel) {
        loop {
            let notified = cancel.notify.notified();
            if cancel.canceled.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    pub(super) fn io_pool() -> &'static IoTaskPool {
        IoTaskPool::get_or_init(TaskPool::default)
    }

    pub(super) fn poll_task<T>(task: &mut Task<T>) -> Option<T> {
        future::block_on(future::poll_once(task))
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
