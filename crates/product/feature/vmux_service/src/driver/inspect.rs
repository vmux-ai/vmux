use bevy_ecs::prelude::Component;
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_transport::service::{RemoteFuture, ServiceProtocolConnection, ServiceProtocolDriver};
use vmux_transport::service_peer::LocalPeer;

pub(crate) struct InspectInput {
    pub correlation_id: u64,
    pub payload_json: String,
    pub reply: oneshot::Sender<(Option<String>, Option<String>)>,
}

#[derive(Component)]
pub(crate) struct InspectInbox(pub(crate) mpsc::Receiver<InspectInput>);

#[derive(Clone)]
pub(crate) struct InspectDriver {
    tx: mpsc::Sender<InspectInput>,
    wake: mpsc::UnboundedSender<()>,
}

impl InspectDriver {
    pub(crate) fn new(wake: mpsc::UnboundedSender<()>) -> (Self, InspectInbox) {
        let (tx, rx) = mpsc::channel(32);
        (Self { tx, wake }, InspectInbox(rx))
    }
}

impl ServiceProtocolDriver for InspectDriver {
    fn connect_local(
        &self,
        _client: u64,
        _peer: &LocalPeer,
        _admitted: bool,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Box<dyn ServiceProtocolConnection> {
        Box::new(InspectConnection {
            local: true,
            driver: self.clone(),
            outbound,
        })
    }

    fn connect(
        &self,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Box<dyn ServiceProtocolConnection> {
        Box::new(InspectConnection {
            local: false,
            driver: self.clone(),
            outbound,
        })
    }
}

struct InspectConnection {
    local: bool,
    driver: InspectDriver,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl ServiceProtocolConnection for InspectConnection {
    fn dispatch(&mut self, message: ClientMessage) -> RemoteFuture<'_, Result<(), ClientMessage>> {
        Box::pin(async move {
            match message {
                ClientMessage::InspectRequest {
                    correlation_id,
                    payload_json,
                } => {
                    if !self.local {
                        let _ = self.outbound.send(ServiceMessage::InspectResponse {
                            correlation_id,
                            payload_json: None,
                            error: Some("service inspection requires local IPC".to_string()),
                        });
                        return Ok(());
                    }
                    let (reply, result) = oneshot::channel();
                    let input = InspectInput {
                        correlation_id,
                        payload_json,
                        reply,
                    };
                    if self.driver.tx.send(input).await.is_ok() {
                        let _ = self.driver.wake.send(());
                        if let Ok((payload_json, error)) = result.await {
                            let _ = self.outbound.send(ServiceMessage::InspectResponse {
                                correlation_id,
                                payload_json,
                                error,
                            });
                        }
                    } else {
                        let _ = self.outbound.send(ServiceMessage::InspectResponse {
                            correlation_id,
                            payload_json: None,
                            error: Some("service inspect queue unavailable".to_string()),
                        });
                    }
                }
                other => return Err(other),
            }
            Ok(())
        })
    }
}
