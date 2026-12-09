use bevy_ecs::prelude::{Bundle, Component};
use tokio::sync::{mpsc, oneshot};
use vmux_api::session::ClientOpId;
use vmux_ecs::SequenceCounter;
use vmux_ecs::channel::SpawnSender;
use vmux_transport::service::{RemoteFuture, RemoteOperationStore};

use super::ServiceWake;
use crate::remote::client_operation::ClientOperationOrder;

#[vmux_ecs::channels]
#[derive(Clone)]
pub(crate) struct ClientOperations {
    claims: SpawnSender<ClaimClientOperation>,
    releases: SpawnSender<ReleaseClientOperation>,
}

impl ClientOperations {
    pub(crate) fn new(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let (senders, receivers) = Self::open_with_waker(ServiceWake::waker(wake));
        (
            senders,
            (
                SequenceCounter::<ClientOperationOrder>::default(),
                receivers,
            ),
        )
    }

    pub(crate) async fn claim(&self, id: ClientOpId) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.claims)
            .send(ClaimClientOperation {
                id,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub(crate) async fn release(&self, id: ClientOpId) {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.releases)
            .send(ReleaseClientOperation {
                id,
                response: Some(response),
            })
            .is_err()
        {
            return;
        }
        let _ = receiver.await;
    }
}

impl RemoteOperationStore for ClientOperations {
    fn claim(&self, id: ClientOpId) -> RemoteFuture<'_, bool> {
        Box::pin(ClientOperations::claim(self, id))
    }

    fn release(&self, id: ClientOpId) -> RemoteFuture<'_, ()> {
        Box::pin(ClientOperations::release(self, id))
    }
}

#[derive(Component)]
pub(crate) struct ClaimClientOperation {
    pub(crate) id: ClientOpId,
    pub(crate) response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
pub(crate) struct ReleaseClientOperation {
    pub(crate) id: ClientOpId,
    pub(crate) response: Option<oneshot::Sender<()>>,
}
