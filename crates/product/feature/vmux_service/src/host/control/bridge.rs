use std::sync::Arc;

use bevy_ecs::prelude::Component;
use tokio::sync::{mpsc, oneshot};
use vmux_api::control::{
    ControlHello, ControlReady, CredentialOffer, CredentialReply, CredentialWithdraw,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_transport::service::{ServiceProtocolConnection, ServiceProtocolHandle};

#[derive(Component)]
pub(super) struct HelloInput {
    pub(super) client: Option<u64>,
    pub(super) request: Option<ControlHello>,
    pub(super) reply: Option<oneshot::Sender<ControlReady>>,
}

#[derive(Component)]
pub(super) struct OfferInput {
    pub(super) client: Option<u64>,
    pub(super) request: Option<CredentialOffer>,
    pub(super) reply: Option<oneshot::Sender<CredentialReply>>,
}

#[derive(Component)]
pub(super) struct WithdrawInput {
    pub(super) client: Option<u64>,
    pub(super) request: Option<CredentialWithdraw>,
    pub(super) reply: Option<oneshot::Sender<CredentialReply>>,
}

#[derive(Component)]
pub(super) struct Inbox {
    pub(super) hello: mpsc::Receiver<HelloInput>,
    pub(super) offer: mpsc::Receiver<OfferInput>,
    pub(super) withdraw: mpsc::Receiver<WithdrawInput>,
}

#[derive(Clone)]
pub(super) struct Driver {
    hello: mpsc::Sender<HelloInput>,
    offer: mpsc::Sender<OfferInput>,
    withdraw: mpsc::Sender<WithdrawInput>,
    wake: mpsc::UnboundedSender<()>,
}

impl Driver {
    pub(super) fn new(wake: mpsc::UnboundedSender<()>) -> (Self, Inbox) {
        let (hello, hellos) = mpsc::channel(16);
        let (offer, offers) = mpsc::channel(16);
        let (withdraw, withdrawals) = mpsc::channel(16);
        (
            Self {
                hello,
                offer,
                withdraw,
                wake,
            },
            Inbox {
                hello: hellos,
                offer: offers,
                withdraw: withdrawals,
            },
        )
    }
}

impl From<Driver> for ServiceProtocolHandle {
    fn from(driver: Driver) -> Self {
        Self::new(move |local, outbound| {
            let connection = Arc::new(Connection {
                client: local.map(|local| local.client),
                driver: driver.clone(),
                outbound,
            });
            ServiceProtocolConnection::stateless(move |message| {
                let conn = Arc::clone(&connection);
                Box::pin(async move {
                    match message {
                        ClientMessage::ControlHello(request) => {
                            let (reply, result) = oneshot::channel();
                            let input = HelloInput {
                                client: conn.client,
                                request: Some(*request),
                                reply: Some(reply),
                            };
                            if conn.driver.hello.send(input).await.is_ok() {
                                let _ = conn.driver.wake.send(());
                                if let Ok(reply) = result.await {
                                    let _ = conn.outbound.send(ServiceMessage::ControlReady(reply));
                                }
                            }
                        }
                        ClientMessage::CredentialOffer(request) => {
                            let (reply, result) = oneshot::channel();
                            let input = OfferInput {
                                client: conn.client,
                                request: Some(*request),
                                reply: Some(reply),
                            };
                            if conn.driver.offer.send(input).await.is_ok() {
                                let _ = conn.driver.wake.send(());
                                if let Ok(reply) = result.await {
                                    let _ =
                                        conn.outbound.send(ServiceMessage::CredentialReply(reply));
                                }
                            }
                        }
                        ClientMessage::CredentialWithdraw(request) => {
                            let (reply, result) = oneshot::channel();
                            let input = WithdrawInput {
                                client: conn.client,
                                request: Some(*request),
                                reply: Some(reply),
                            };
                            if conn.driver.withdraw.send(input).await.is_ok() {
                                let _ = conn.driver.wake.send(());
                                if let Ok(reply) = result.await {
                                    let _ =
                                        conn.outbound.send(ServiceMessage::CredentialReply(reply));
                                }
                            }
                        }
                        other => return Err(other),
                    }
                    Ok(())
                })
            })
        })
    }
}

struct Connection {
    client: Option<u64>,
    driver: Driver,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}
