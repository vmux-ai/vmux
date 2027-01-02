use std::future::{Future, IntoFuture};
use std::io;
use std::pin::Pin;
use std::time::{Duration, Instant};

use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_api::remote::Observation;
use vmux_ecs::time::Clock;
use vmux_process::{Runtime, RuntimeCall};
use vmux_transport::service::{
    ServiceClientRead, ServiceCodec, ServiceMessageWrite, ServiceProtocolConnection,
    ServiceProtocolHandle,
};

#[derive(Clone)]
pub(crate) struct ConnectionRuntime {
    pub(crate) processes: Runtime,
    pub(crate) protocols: Vec<ServiceProtocolHandle>,
    pub(crate) shutdown: mpsc::Sender<()>,
    pub(crate) started_at: Instant,
    pub(crate) observations: Option<watch::Receiver<Observation>>,
    pub(crate) admitted: bool,
}

pub(crate) struct Connection {
    pub(crate) stream: UnixStream,
    pub(crate) runtime: ConnectionRuntime,
}

impl IntoFuture for Connection {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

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
            let (outbound, inbound) = mpsc::unbounded_channel();
            let (reply_tx, reply_rx) = mpsc::unbounded_channel();
            let mut protocols = ProtocolRouter::from((protocols.as_slice(), &outbound)).0;
            let writer_task = ConnectionWriter::from((writer, inbound, reply_rx));
            let mut observation_task: Option<JoinHandle<()>> = None;

            let outcome = loop {
                let read = ServiceClientRead {
                    codec: ServiceCodec::default(),
                    reader: &mut reader,
                };
                let message = match read.await {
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
                            let stream = ObservationStream {
                                observations,
                                outbound: outbound.clone(),
                            };
                            observation_task = Some(SpawnedObservationStream::from(stream).0);
                        }
                    }
                    ClientMessage::SubscribeRemoteObservations => {}
                    ClientMessage::Shutdown => {
                        tracing::info!("shutdown requested by client; draining");
                        let _ = RuntimeCall::<()>::from(&processes).await;
                        let message = ServiceMessage::ProcessList {
                            processes: Vec::new(),
                        };
                        let response = ConnectionReply(&reply_tx, message).await;
                        shutdown_tx.send(()).await.ok();
                        break response;
                    }
                    ClientMessage::Status => {
                        let uptime_secs = Instant::from(&Clock::default())
                            .saturating_duration_since(started_at)
                            .as_secs();
                        let message = ServiceMessage::StatusResponse {
                            uptime_secs,
                            process_count: RuntimeCall::<u32>::from(&processes)
                                .await
                                .unwrap_or_default(),
                        };
                        if let Err(error) = ConnectionReply(&reply_tx, message).await {
                            break Err(error);
                        }
                    }
                    message => {
                        let dispatch = ProtocolDispatch {
                            protocols: &mut protocols,
                            pending: message,
                        };
                        dispatch.await;
                    }
                }
            };

            for protocol in &mut protocols {
                (protocol.disconnect)().await;
            }
            if let Some(task) = observation_task {
                task.abort();
                let _ = task.await;
            }
            drop(outbound);
            drop(reply_tx);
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
                .map(|protocol| (protocol.0)(None, outbound.clone()))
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
                match (protocol.dispatch)(pending).await {
                    Ok(()) => return,
                    Err(message) => pending = message,
                }
            }
            tracing::warn!("unsupported local service request");
        })
    }
}

type ReplyChannel = (ServiceMessage, oneshot::Sender<io::Result<()>>);

struct ConnectionReply<'a>(&'a mpsc::UnboundedSender<ReplyChannel>, ServiceMessage);

impl<'a> IntoFuture for ConnectionReply<'a> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (done_tx, done_rx) = oneshot::channel();
            if self.0.send((self.1, done_tx)).is_err() {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "connection writer closed",
                ));
            }
            match done_rx.await {
                Ok(result) => result,
                Err(_) => Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "connection writer closed",
                )),
            }
        })
    }
}

struct ConnectionWriter(JoinHandle<()>);

impl
    From<(
        OwnedWriteHalf,
        mpsc::UnboundedReceiver<ServiceMessage>,
        mpsc::UnboundedReceiver<ReplyChannel>,
    )> for ConnectionWriter
{
    fn from(
        (mut writer, mut inbound, mut replies): (
            OwnedWriteHalf,
            mpsc::UnboundedReceiver<ServiceMessage>,
            mpsc::UnboundedReceiver<ReplyChannel>,
        ),
    ) -> Self {
        Self(tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    reply = replies.recv() => match reply {
                        Some((message, done)) => {
                            let result = ServiceMessageWrite {
                                codec: ServiceCodec::default(),
                                writer: &mut writer,
                                message: &message,
                            }
                            .await;
                            let failed = result.is_err();
                            let _ = done.send(result);
                            if failed {
                                break;
                            }
                        }
                        None => {
                            while let Some(message) = inbound.recv().await {
                                if (ServiceMessageWrite {
                                    codec: ServiceCodec::default(),
                                    writer: &mut writer,
                                    message: &message,
                                })
                                .await
                                .is_err()
                                {
                                    break;
                                }
                            }
                            break;
                        }
                    },
                    message = inbound.recv() => match message {
                        Some(message) => {
                            if (ServiceMessageWrite {
                                codec: ServiceCodec::default(),
                                writer: &mut writer,
                                message: &message,
                            })
                            .await
                            .is_err()
                            {
                                break;
                            }
                        }
                        None => break,
                    },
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
            if time::timeout(Duration::from_millis(250), &mut self.0)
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
    observations: watch::Receiver<Observation>,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

struct SpawnedObservationStream(JoinHandle<()>);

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
    use vmux_api::remote::RemotePhase;
    use vmux_process::RuntimeBundle;
    use vmux_transport::service::{ServiceClientWrite, ServiceMessageRead};

    use super::*;

    #[tokio::test]
    async fn failed_status_write_releases_the_observation_stream_before_returning() {
        let (mut client, stream) = UnixStream::pair().unwrap();
        let (wake, _) = mpsc::unbounded_channel();
        let owner = RuntimeBundle::from(wake);
        let processes = owner.handle.0.clone();
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: RemotePhase::Disabled,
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
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut client,
            message: &ClientMessage::SubscribeRemoteObservations,
        }
        .await
        .unwrap();
        assert!(matches!(
            ServiceMessageRead {
                codec: ServiceCodec::default(),
                reader: &mut client,
            }
            .await
            .unwrap(),
            Some(ServiceMessage::RemoteObserved(_))
        ));
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut client,
            message: &ClientMessage::Status,
        }
        .await
        .unwrap();
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !task.is_finished() {
            app.update();
            assert!(Instant::now() < deadline);
            time::sleep(Duration::from_millis(1)).await;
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
        let (mut client, stream) = UnixStream::pair().unwrap();
        let (wake, _) = mpsc::unbounded_channel();
        let owner = RuntimeBundle::from(wake);
        let processes = owner.handle.0.clone();
        let mut app = bevy_app::App::new();
        app.add_plugins(vmux_process::ProcessPlugin);
        app.world_mut().spawn(owner);
        let (shutdown, _) = mpsc::channel(1);
        let (observations, receiver) = watch::channel(Observation {
            epoch: uuid::Uuid::new_v4(),
            revision: 1,
            phase: RemotePhase::Disabled,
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
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut client,
            message: &ClientMessage::SubscribeRemoteObservations,
        }
        .await
        .unwrap();
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut client,
            message: &ClientMessage::Status,
        }
        .await
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let response = loop {
            app.update();
            match time::timeout(
                Duration::from_millis(20),
                ServiceMessageRead {
                    codec: ServiceCodec::default(),
                    reader: &mut client,
                },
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
