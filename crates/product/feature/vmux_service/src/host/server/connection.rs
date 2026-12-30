use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{mpsc, watch};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::time::Clock;
use vmux_process::Runtime;
use vmux_transport::service::{ServiceCodec, ServiceProtocolConnection, ServiceProtocolHandle};

#[derive(Clone)]
pub(crate) struct ConnectionRuntime {
    pub(crate) processes: Runtime,
    pub(crate) protocols: Vec<ServiceProtocolHandle>,
    pub(crate) shutdown: mpsc::Sender<()>,
    pub(crate) started_at: Instant,
    pub(crate) observations: Option<watch::Receiver<vmux_api::remote::Observation>>,
    pub(crate) admitted: bool,
}

pub(crate) struct Connection {
    pub(crate) stream: tokio::net::UnixStream,
    pub(crate) runtime: ConnectionRuntime,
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
            let mut protocols = ProtocolRouter::from((protocols.as_slice(), &outbound)).0;
            let writer_task = ConnectionWriter::from((writer.clone(), inbound));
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
                                SpawnedObservationStream::from(ObservationStream {
                                    observations,
                                    outbound: outbound.clone(),
                                })
                                .0,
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
                    message => {
                        ProtocolDispatch {
                            protocols: &mut protocols,
                            pending: message,
                        }
                        .await;
                    }
                }
            };

            for protocol in &mut protocols {
                protocol.disconnect().await;
            }
            if let Some(task) = observation_task {
                task.abort();
                let _ = task.await;
            }
            drop(outbound);
            writer_task.await;
            outcome
        })
    }
}

struct ProtocolRouter(Vec<ServiceProtocolConnection>);

impl
    From<(
        &[ServiceProtocolHandle],
        &mpsc::UnboundedSender<ServiceMessage>,
    )> for ProtocolRouter
{
    fn from(
        (drivers, outbound): (
            &[ServiceProtocolHandle],
            &mpsc::UnboundedSender<ServiceMessage>,
        ),
    ) -> Self {
        Self(
            drivers
                .iter()
                .map(|protocol| protocol.connect(outbound.clone()))
                .collect(),
        )
    }
}

struct ProtocolDispatch<'a> {
    protocols: &'a mut [ServiceProtocolConnection],
    pending: ClientMessage,
}

impl<'a> IntoFuture for ProtocolDispatch<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut pending = self.pending;
            for protocol in self.protocols {
                match protocol.dispatch(pending).await {
                    Ok(()) => return,
                    Err(message) => pending = message,
                }
            }
            tracing::warn!("unsupported local service request");
        })
    }
}

type SharedWriteHalf = Arc<tokio::sync::Mutex<tokio::net::unix::OwnedWriteHalf>>;

struct ConnectionWriter(tokio::task::JoinHandle<()>);

impl From<(SharedWriteHalf, mpsc::UnboundedReceiver<ServiceMessage>)> for ConnectionWriter {
    fn from(
        (writer, mut inbound): (SharedWriteHalf, mpsc::UnboundedReceiver<ServiceMessage>),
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
}

impl IntoFuture for ConnectionWriter {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            if tokio::time::timeout(std::time::Duration::from_millis(250), &mut self.0)
                .await
                .is_err()
            {
                self.0.abort();
                let _ = self.0.await;
            }
        })
    }
}

struct ObservationStream {
    observations: watch::Receiver<vmux_api::remote::Observation>,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

struct SpawnedObservationStream(tokio::task::JoinHandle<()>);

impl From<ObservationStream> for SpawnedObservationStream {
    fn from(mut stream: ObservationStream) -> Self {
        Self(tokio::spawn(async move {
            loop {
                let observation = stream.observations.borrow_and_update().clone();
                if stream
                    .outbound
                    .send(ServiceMessage::RemoteObserved(observation))
                    .is_err()
                {
                    return;
                }
                if stream.observations.changed().await.is_err() {
                    return;
                }
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_status_write_releases_the_observation_stream_before_returning() {
        let (mut client, stream) = tokio::net::UnixStream::pair().unwrap();
        let (wake, _) = mpsc::unbounded_channel();
        let (processes, owner) = Runtime::new(wake);
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(vmux_api::remote::Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: vmux_api::remote::RemotePhase::Disabled,
        });
        let runtime = ConnectionRuntime {
            processes,
            protocols: Vec::new(),
            shutdown,
            started_at: Instant::now(),
            observations: Some(receiver),
            admitted: true,
        };
        let task = tokio::spawn(Connection { stream, runtime }.into_future());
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
        let (processes, owner) = Runtime::new(wake);
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(vmux_api::remote::Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: vmux_api::remote::RemotePhase::Disabled,
        });
        let runtime = ConnectionRuntime {
            processes,
            protocols: Vec::new(),
            shutdown,
            started_at: Instant::now(),
            observations: Some(receiver),
            admitted: false,
        };
        let task = tokio::spawn(Connection { stream, runtime }.into_future());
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
