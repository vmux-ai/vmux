use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use super::authorization::{RemoteAuthorizationClient, RemoteAuthorizations};
use crate::AuthorizationOutcome;
use crate::storage::authorization::{AuthenticateRequest, RevalidateRequest};
#[cfg(test)]
pub(crate) use session::RegistrationLease;
use session::SessionLease;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use session::UnentitledMarked;
pub(crate) use session::{
    SessionEnded, SessionPublisher, SessionSenders, SessionStarted, UnentitledCleared,
};
use stream::ControlStream;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::live;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{self, MissedTickBehavior};
use vmux_transport::DeviceId;
use vmux_transport::framing::{
    Frame, FrameError, FrameStream, FrameStreamAccept, FrameStreamOpen, JsonFrame,
};
use vmux_transport::quic::endpoint::{QuicServerEndpoint, SelfSignedIdentity};
use vmux_transport::quic::tunnel::TunnelSocket;
use vmux_transport::quic::{
    ClientCredential, ClientSetup, CloseCode, MessageType, SessionAccepted,
};
use vmux_transport::service::RemoteDriverHandle;

pub(super) mod session;
mod stream;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct RemoteState {
    pub(crate) device_id: DeviceId,
    pub(crate) relay_token: Arc<str>,
    pub(crate) authorizations: RemoteAuthorizations,
    pub(crate) remote: RemoteDriverHandle,
    pub(crate) sessions: SessionPublisher,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    Unauthorized,
    RemoteDisabled,
    Malformed,
    UnsupportedFraming,
}

impl From<Rejection> for CloseCode {
    fn from(rejection: Rejection) -> Self {
        match rejection {
            Rejection::Unauthorized => Self::Unauthorized,
            Rejection::RemoteDisabled => Self::RemoteDisabled,
            Rejection::Malformed | Rejection::UnsupportedFraming => Self::ProtocolError,
        }
    }
}

#[cfg(test)]
impl Rejection {
    pub fn close_code(self) -> CloseCode {
        CloseCode::from(self)
    }
}

impl From<FrameError> for Rejection {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::UnsupportedVersion(_) => Self::UnsupportedFraming,
            _ => Self::Malformed,
        }
    }
}

struct ActiveAuthorization {
    client_id: DeviceId,
    device_token: String,
}

struct AdmitConnection<'a> {
    connection: &'a quinn::Connection,
    state: &'a RemoteState,
    liveness: &'a watch::Receiver<bool>,
}

impl<'a> IntoFuture for AdmitConnection<'a> {
    type Output = Option<ActiveAuthorization>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut stopped = self.liveness.clone();
            let pre_auth = time::timeout(Duration::from_secs(10), async {
                let (send, mut recv) = self
                    .connection
                    .accept_bi()
                    .await
                    .map_err(|_| Rejection::Malformed)?;
                let frame = FrameStreamAccept {
                    stream: FrameStream::SETUP,
                    reader: &mut recv,
                }
                .await?;
                let setup =
                    JsonFrame::<ClientSetup>::try_from((&frame, MessageType::CLIENT_SETUP))?.0;
                if !*self.liveness.borrow() {
                    return Err(Rejection::RemoteDisabled);
                }
                let credential = setup.credential.clone();
                let outcome = AuthenticateRequest {
                    client: RemoteAuthorizationClient(&self.state.authorizations),
                    client_id: setup.client_id.clone(),
                    credential: credential.clone(),
                }
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "remote quic: authorization store failed");
                    Rejection::Unauthorized
                })?
                .ok_or(Rejection::Unauthorized)?;
                let admitted = match outcome {
                    AuthorizationOutcome::Accepted => {
                        let ClientCredential::Device(device_token) = credential else {
                            return Err(Rejection::Unauthorized);
                        };
                        (
                            SessionAccepted::default(),
                            ActiveAuthorization {
                                client_id: setup.client_id,
                                device_token,
                            },
                        )
                    }
                    AuthorizationOutcome::Paired { device_token } => (
                        SessionAccepted {
                            device_token: Some(device_token.clone()),
                        },
                        ActiveAuthorization {
                            client_id: setup.client_id,
                            device_token,
                        },
                    ),
                };
                Ok::<_, Rejection>((send, admitted))
            });
            let admitted = tokio::select! {
                result = pre_auth => match result {
                    Ok(inner) => inner,
                    Err(_) => Err(Rejection::Malformed),
                },
                _ = stopped.wait_for(|live| !*live) => {
                    self.connection.close(u32::from(CloseCode::RemoteDisabled).into(), b"remote off");
                    return None;
                }
            };
            if !*self.liveness.borrow() {
                self.connection
                    .close(u32::from(CloseCode::RemoteDisabled).into(), b"remote off");
                return None;
            }
            let (mut send, (accepted, authorization)) = match admitted {
                Ok(admitted) => admitted,
                Err(rejection) => {
                    tracing::info!(?rejection, "remote quic: connection refused");
                    self.connection
                        .close(u32::from(CloseCode::from(rejection)).into(), b"refused");
                    return None;
                }
            };
            let Ok(frame) = Frame::try_from((MessageType::SESSION_ACCEPTED, &accepted)) else {
                self.connection
                    .close(u32::from(CloseCode::ProtocolError).into(), b"setup");
                return None;
            };
            if (FrameStreamOpen {
                stream: FrameStream::SETUP,
                writer: &mut send,
                frame: &frame,
            })
            .await
            .is_err()
                || send.finish().is_err()
            {
                return None;
            }
            Some(authorization)
        })
    }
}

struct RemoteConnection {
    connection: quinn::Connection,
    state: RemoteState,
    liveness: watch::Receiver<bool>,
}

impl RemoteConnection {
    const AUTHORIZATION_POLL: Duration = Duration::from_secs(1);

    #[cfg(test)]
    fn new(
        connection: quinn::Connection,
        state: RemoteState,
        liveness: watch::Receiver<bool>,
    ) -> Self {
        Self {
            connection,
            state,
            liveness,
        }
    }

    #[cfg(test)]
    async fn serve(self) {
        self.await;
    }
}

impl IntoFuture for RemoteConnection {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(authorization) = (AdmitConnection {
                connection: &self.connection,
                state: &self.state,
                liveness: &self.liveness,
            })
            .await
            else {
                return;
            };
            let _session = SessionLease::from((
                &self.state.sessions,
                self.connection.stable_id(),
                authorization.client_id.clone(),
            ));
            let mut authorization_poll = time::interval(Self::AUTHORIZATION_POLL);
            authorization_poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
            authorization_poll.tick().await;
            let mut streams = JoinSet::new();
            let close_code = loop {
                tokio::select! {
                    changed = self.liveness.changed() => {
                        if changed.is_err() || !*self.liveness.borrow() {
                            break CloseCode::RemoteDisabled;
                        }
                    }
                    _ = authorization_poll.tick() => {
                        let current = match (RevalidateRequest {
                            client: RemoteAuthorizationClient(&self.state.authorizations),
                            client_id: authorization.client_id.clone(),
                            device_token: authorization.device_token.clone(),
                        })
                        .await
                        {
                            Ok(authorized) => authorized,
                            Err(error) => {
                                tracing::warn!(%error, "remote quic: authorization revalidation failed");
                                false
                            }
                        };
                        if !current {
                            break CloseCode::Unauthorized;
                        }
                    }
                    accepted = self.connection.accept_bi() => {
                        match accepted {
                            Ok((mut send, mut recv)) if streams.len() >= 128 => {
                                let code = u32::from(CloseCode::ProtocolError).into();
                                let _ = send.reset(code);
                                let _ = recv.stop(code);
                            }
                            Ok((send, recv)) => {
                                streams.spawn(
                                    ControlStream {
                                        send,
                                        recv,
                                        state: self.state.clone(),
                                    }
                                    .into_future(),
                                );
                            }
                            Err(_) => break CloseCode::ProtocolError,
                        }
                    }
                    _ = streams.join_next(), if !streams.is_empty() => {}
                }
            };
            self.connection
                .close(u32::from(close_code).into(), b"remote closed");
            streams.abort_all();
            while streams.join_next().await.is_some() {}
        })
    }
}

pub(crate) struct InnerEndpoint(quinn::Endpoint);

impl TryFrom<(Arc<TunnelSocket>, &SelfSignedIdentity)> for InnerEndpoint {
    type Error = String;

    fn try_from(
        (socket, identity): (Arc<TunnelSocket>, &SelfSignedIdentity),
    ) -> Result<Self, String> {
        QuicServerEndpoint::try_from((socket as Arc<dyn quinn::AsyncUdpSocket>, identity))
            .map(|endpoint| Self(endpoint.0))
            .map_err(|error| error.to_string())
    }
}

pub(crate) type AcceptEndpointFn<'a> = Box<
    dyn FnOnce(
            RemoteState,
            watch::Receiver<bool>,
            quinn::Connection,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>
        + 'a,
>;

impl<'a> From<&'a InnerEndpoint> for AcceptEndpointFn<'a> {
    fn from(endpoint: &'a InnerEndpoint) -> Self {
        Box::new(move |state, liveness, control| {
            Box::pin(async move {
                let mut connections = JoinSet::new();
                loop {
                    tokio::select! {
                        _ = super::quic_dialer::RemoteStopped(liveness.clone()) => {
                            control.close(u32::from(CloseCode::RemoteDisabled).into(), b"remote off");
                            endpoint.0.close(u32::from(CloseCode::RemoteDisabled).into(), b"remote off");
                            break;
                        }
                        _ = control.closed() => {
                            endpoint.0.close(u32::from(CloseCode::RemoteDisabled).into(), b"control closed");
                            break;
                        }
                        incoming = endpoint.0.accept() => {
                            let Some(incoming) = incoming else { break };
                            if connections.len() >= 64 {
                                incoming.refuse();
                                continue;
                            }
                            let state = state.clone();
                            let liveness = liveness.clone();
                            connections.spawn(async move {
                                let stopped = liveness.clone();
                                tokio::select! {
                                    connected = time::timeout(Duration::from_secs(10), incoming) => match connected {
                                        Ok(Ok(connection)) => RemoteConnection { connection, state, liveness }.await,
                                        Ok(Err(error)) => tracing::debug!(%error, "remote quic: handshake failed"),
                                        Err(_) => tracing::debug!("remote quic: handshake timed out"),
                                    },
                                    _ = super::quic_dialer::RemoteStopped(stopped) => {}
                                }
                            });
                        }
                        _ = connections.join_next(), if !connections.is_empty() => {}
                    }
                }
                while connections.join_next().await.is_some() {}
            })
        })
    }
}
