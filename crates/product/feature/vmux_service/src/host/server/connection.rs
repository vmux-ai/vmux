use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{mpsc, watch};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::time::Clock;
use vmux_process::ProcessRuntime;
use vmux_transport::service::{LocalProtocol, ServiceCodec, ServiceProtocolDriver};
use vmux_transport::service_peer::LocalPeer;

#[derive(Clone)]
pub(crate) struct ConnectionRuntime {
    processes: ProcessRuntime,
    protocols: Vec<Arc<dyn ServiceProtocolDriver>>,
    shutdown: mpsc::Sender<()>,
    started_at: Instant,
    observations: Option<watch::Receiver<vmux_api::remote::Observation>>,
    admitted: bool,
}

impl ConnectionRuntime {
    pub(crate) fn with_local(
        mut self,
        client: u64,
        protocol: Arc<dyn ServiceProtocolDriver>,
        peer: LocalPeer,
        admitted: bool,
    ) -> Self {
        self.admitted |= admitted;
        self.protocols.push(Arc::new(LocalProtocol::new(
            client, protocol, peer, admitted,
        )));
        self
    }

    pub(crate) fn new(
        processes: ProcessRuntime,
        protocols: Vec<Arc<dyn ServiceProtocolDriver>>,
        shutdown: mpsc::Sender<()>,
        started_at: Instant,
    ) -> Self {
        Self {
            processes,
            protocols,
            shutdown,
            started_at,
            observations: None,
            admitted: false,
        }
    }

    pub(crate) fn observations(
        mut self,
        observations: Option<watch::Receiver<vmux_api::remote::Observation>>,
    ) -> Self {
        self.observations = observations;
        self
    }

    pub(crate) fn admitted(mut self, admitted: bool) -> Self {
        self.admitted = admitted;
        self
    }
}

pub(crate) struct Connection {
    stream: tokio::net::UnixStream,
    runtime: ConnectionRuntime,
}

impl Connection {
    pub(crate) fn new(stream: tokio::net::UnixStream, runtime: ConnectionRuntime) -> Self {
        Self { stream, runtime }
    }
}

impl IntoFuture for Connection {
    type Output = std::io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Self { stream, runtime } = self;
            let ConnectionRuntime {
                processes,
                protocols,
                shutdown: shutdown_tx,
                started_at,
                mut observations,
                admitted,
            } = runtime;
            let (mut reader, writer) = stream.into_split();
            let writer = Arc::new(tokio::sync::Mutex::new(writer));

            let (outbound, inbound) = mpsc::unbounded_channel();
            let mut protocols = ProtocolRouter::connect(&protocols, &outbound);
            let writer_task = ConnectionWriter::spawn(writer.clone(), inbound);
            let mut observation_task: Option<tokio::task::JoinHandle<()>> = None;

            let outcome = loop {
                let message = match ServiceCodec::default().read_client(&mut reader).await {
                    Ok(Some(message)) => message,
                    Ok(None) => break Ok(()),
                    Err(error) => {
                        tracing::warn!(%error, "client stream ended mid-frame");
                        break Err(error);
                    }
                };
                match message {
                    ClientMessage::SubscribeRemoteObservations if !admitted => {
                        tracing::warn!(
                            "rejected remote observation subscription from unadmitted peer"
                        );
                    }
                    ClientMessage::SubscribeRemoteObservations if observation_task.is_none() => {
                        if let Some(observations) = observations.take() {
                            observation_task = Some(
                                ObservationStream {
                                    observations,
                                    outbound: outbound.clone(),
                                }
                                .start(),
                            );
                        }
                    }
                    ClientMessage::SubscribeRemoteObservations => {}
                    ClientMessage::Shutdown => {
                        tracing::info!("shutdown requested by client; draining");
                        let _ = processes.shutdown().await;
                        let response = ServiceMessage::ProcessList {
                            processes: Vec::new(),
                        };
                        let mut writer = writer.lock().await;
                        let response = ServiceCodec::default()
                            .write_service(&mut *writer, &response)
                            .await;
                        shutdown_tx.send(()).await.ok();
                        break response;
                    }
                    ClientMessage::Status => {
                        let uptime_secs = Clock::real()
                            .now()
                            .saturating_duration_since(started_at)
                            .as_secs();
                        let response = ServiceMessage::StatusResponse {
                            uptime_secs,
                            process_count: processes.count().await.unwrap_or_default(),
                        };
                        let mut writer = writer.lock().await;
                        if let Err(error) = ServiceCodec::default()
                            .write_service(&mut *writer, &response)
                            .await
                        {
                            break Err(error);
                        }
                    }
                    message => protocols.dispatch(message).await,
                }
            };

            protocols.disconnect().await;
            if let Some(task) = observation_task {
                task.abort();
                let _ = task.await;
            }
            drop(outbound);
            writer_task.drain().await;
            outcome
        })
    }
}

struct ProtocolRouter(Vec<Box<dyn vmux_transport::service::ServiceProtocolConnection>>);

impl ProtocolRouter {
    fn connect(
        drivers: &[Arc<dyn ServiceProtocolDriver>],
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
    ) -> Self {
        Self(
            drivers
                .iter()
                .map(|protocol| protocol.connect(outbound.clone()))
                .collect(),
        )
    }

    async fn dispatch(&mut self, mut pending: ClientMessage) {
        for protocol in &mut self.0 {
            match protocol.dispatch(pending).await {
                Ok(()) => return,
                Err(message) => pending = message,
            }
        }
        tracing::warn!("unsupported local service request");
    }

    async fn disconnect(mut self) {
        for protocol in &mut self.0 {
            protocol.disconnect().await;
        }
    }
}

struct ConnectionWriter(tokio::task::JoinHandle<()>);

impl ConnectionWriter {
    fn spawn(
        writer: Arc<tokio::sync::Mutex<tokio::net::unix::OwnedWriteHalf>>,
        mut inbound: mpsc::UnboundedReceiver<ServiceMessage>,
    ) -> Self {
        Self(tokio::spawn(async move {
            while let Some(message) = inbound.recv().await {
                let mut writer = writer.lock().await;
                if ServiceCodec::default()
                    .write_service(&mut *writer, &message)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }))
    }

    async fn drain(mut self) {
        if tokio::time::timeout(std::time::Duration::from_millis(250), &mut self.0)
            .await
            .is_err()
        {
            self.0.abort();
            let _ = self.0.await;
        }
    }
}

struct ObservationStream {
    observations: watch::Receiver<vmux_api::remote::Observation>,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl ObservationStream {
    fn start(mut self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                let observation = self.observations.borrow_and_update().clone();
                if self
                    .outbound
                    .send(ServiceMessage::RemoteObserved(observation))
                    .is_err()
                {
                    return;
                }
                if self.observations.changed().await.is_err() {
                    return;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_status_write_releases_the_observation_stream_before_returning() {
        let (mut client, stream) = tokio::net::UnixStream::pair().unwrap();
        let (wake, _) = mpsc::unbounded_channel();
        let (processes, owner) = ProcessRuntime::new(wake);
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(vmux_api::remote::Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: vmux_api::remote::RemotePhase::Disabled,
        });
        let runtime = ConnectionRuntime::new(processes, Vec::new(), shutdown, Instant::now())
            .admitted(true)
            .observations(Some(receiver));
        let task = tokio::spawn(Connection::new(stream, runtime).into_future());
        ServiceCodec::default()
            .write_client(&mut client, &ClientMessage::SubscribeRemoteObservations)
            .await
            .unwrap();
        assert!(matches!(
            ServiceCodec::default()
                .read_service(&mut client)
                .await
                .unwrap(),
            Some(ServiceMessage::RemoteObserved(_))
        ));
        ServiceCodec::default()
            .write_client(&mut client, &ClientMessage::Status)
            .await
            .unwrap();
        drop(client);
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        while !task.is_finished() {
            app.update();
            assert!(Instant::now() < deadline);
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        assert!(task.await.unwrap().is_err());
        assert_eq!(
            observations.receiver_count(),
            0,
            "failed connection must drain its owned observation task"
        );
    }

    #[tokio::test]
    async fn unadmitted_peer_cannot_subscribe_to_remote_observations() {
        let (mut client, stream) = tokio::net::UnixStream::pair().unwrap();
        let (wake, _) = mpsc::unbounded_channel();
        let (processes, owner) = ProcessRuntime::new(wake);
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(vmux_api::remote::Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: vmux_api::remote::RemotePhase::Disabled,
        });
        let runtime = ConnectionRuntime::new(processes, Vec::new(), shutdown, Instant::now())
            .admitted(false)
            .observations(Some(receiver));
        let task = tokio::spawn(Connection::new(stream, runtime).into_future());
        ServiceCodec::default()
            .write_client(&mut client, &ClientMessage::SubscribeRemoteObservations)
            .await
            .unwrap();
        ServiceCodec::default()
            .write_client(&mut client, &ClientMessage::Status)
            .await
            .unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        let response = loop {
            app.update();
            match tokio::time::timeout(
                std::time::Duration::from_millis(20),
                ServiceCodec::default().read_service(&mut client),
            )
            .await
            {
                Ok(result) => break result.unwrap(),
                Err(_) => assert!(Instant::now() < deadline),
            }
        };
        assert!(matches!(
            response,
            Some(ServiceMessage::StatusResponse { .. })
        ));
        assert_eq!(observations.receiver_count(), 1);
        drop(client);
        let _ = task.await;
    }
}
