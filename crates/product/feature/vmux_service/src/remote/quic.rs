use std::sync::Arc;
use std::time::Duration;

use super::authorization::{RemoteAuthorizationClient, RemoteAuthorizations};
use crate::AuthorizationOutcome;
pub(crate) use session::{SessionEnded, SessionPublisher, SessionStarted};
use stream::ControlStream;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::live;
use tokio::sync::watch;
use vmux_transport::DeviceId;
use vmux_transport::framing::{Frame, FrameError, FrameStream};
use vmux_transport::quic::endpoint::SelfSignedIdentity;
use vmux_transport::quic::{
    ClientCredential, ClientSetup, CloseCode, MessageType, SessionAccepted,
};
use vmux_transport::service::RemoteDriver;

mod session;
mod stream;
#[cfg(test)]
mod tests;

#[derive(Clone, bevy_ecs::prelude::Component)]
#[component(immutable)]
pub(crate) struct RemoteState {
    pub(crate) device_id: DeviceId,
    pub(crate) relay_token: Arc<str>,
    pub(crate) authorizations: RemoteAuthorizations,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) remote: Arc<dyn RemoteDriver>,
    pub(crate) sessions: SessionPublisher,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    Unauthorized,
    RemoteDisabled,
    Malformed,
    UnsupportedFraming,
}

impl Rejection {
    pub fn close_code(self) -> CloseCode {
        match self {
            Self::Unauthorized => CloseCode::Unauthorized,
            Self::RemoteDisabled => CloseCode::RemoteDisabled,
            Self::Malformed | Self::UnsupportedFraming => CloseCode::ProtocolError,
        }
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

struct RemoteAdmission<'a>(&'a RemoteState);

impl RemoteAdmission<'_> {
    async fn admit(
        &self,
        setup: ClientSetup,
        remote_enabled: bool,
    ) -> Result<(SessionAccepted, ActiveAuthorization), Rejection> {
        if !remote_enabled {
            return Err(Rejection::RemoteDisabled);
        }
        let credential = setup.credential.clone();
        let outcome = RemoteAuthorizationClient(&self.0.authorizations)
            .authenticate(setup.client_id.clone(), credential.clone())
            .await
            .map_err(|error| {
                tracing::warn!(%error, "remote quic: authorization store failed");
                Rejection::Unauthorized
            })?
            .ok_or(Rejection::Unauthorized)?;
        match outcome {
            AuthorizationOutcome::Accepted => {
                let ClientCredential::Device(device_token) = credential else {
                    return Err(Rejection::Unauthorized);
                };
                Ok((
                    SessionAccepted::default(),
                    ActiveAuthorization {
                        client_id: setup.client_id,
                        device_token,
                    },
                ))
            }
            AuthorizationOutcome::Paired { device_token } => Ok((
                SessionAccepted {
                    device_token: Some(device_token.clone()),
                },
                ActiveAuthorization {
                    client_id: setup.client_id,
                    device_token,
                },
            )),
        }
    }

    async fn read_setup(stream: &mut quinn::RecvStream) -> Result<ClientSetup, Rejection> {
        let frame = FrameStream::SETUP.accept(stream).await?;
        Ok(frame.read_json::<ClientSetup>(MessageType::CLIENT_SETUP)?)
    }
}

struct ActiveAuthorization {
    client_id: DeviceId,
    device_token: String,
}

impl ActiveAuthorization {
    async fn is_current(&self, state: &RemoteState) -> bool {
        match RemoteAuthorizationClient(&state.authorizations)
            .authorizes(self.client_id.clone(), self.device_token.clone())
            .await
        {
            Ok(authorized) => authorized,
            Err(error) => {
                tracing::warn!(%error, "remote quic: authorization revalidation failed");
                false
            }
        }
    }
}

struct RemoteConnection {
    connection: quinn::Connection,
    state: RemoteState,
    liveness: watch::Receiver<bool>,
}

impl RemoteConnection {
    const AUTHORIZATION_POLL: Duration = Duration::from_secs(1);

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

    async fn serve(mut self) {
        let mut stopped = self.liveness.clone();
        let pre_auth = tokio::time::timeout(Duration::from_secs(10), async {
            let (send, mut recv) = self
                .connection
                .accept_bi()
                .await
                .map_err(|_| Rejection::Malformed)?;
            let setup = RemoteAdmission::read_setup(&mut recv).await?;
            let enabled = *self.liveness.borrow();
            let admitted = RemoteAdmission(&self.state).admit(setup, enabled).await?;
            Ok::<_, Rejection>((send, admitted))
        });
        let admitted = tokio::select! {
            result = pre_auth => match result {
                Ok(inner) => inner,
                Err(_) => Err(Rejection::Malformed),
            },
            _ = stopped.wait_for(|live| !*live) => {
                self.connection.close(CloseCode::RemoteDisabled.as_u32().into(), b"remote off");
                return;
            }
        };
        if !*self.liveness.borrow() {
            self.connection
                .close(CloseCode::RemoteDisabled.as_u32().into(), b"remote off");
            return;
        }

        let (mut send, (accepted, authorization)) = match admitted {
            Ok(admitted) => admitted,
            Err(rejection) => {
                tracing::info!(?rejection, "remote quic: connection refused");
                self.connection
                    .close(rejection.close_code().as_u32().into(), b"refused");
                return;
            }
        };

        let Ok(frame) = Frame::json(MessageType::SESSION_ACCEPTED, &accepted) else {
            self.connection
                .close(CloseCode::ProtocolError.as_u32().into(), b"setup");
            return;
        };
        if FrameStream::SETUP.open(&mut send, &frame).await.is_err() || send.finish().is_err() {
            return;
        }
        let _session = self
            .state
            .sessions
            .open(self.connection.stable_id(), authorization.client_id.clone());
        let mut authorization_poll = tokio::time::interval(Self::AUTHORIZATION_POLL);
        authorization_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        authorization_poll.tick().await;
        let mut streams = tokio::task::JoinSet::new();

        loop {
            tokio::select! {
                changed = self.liveness.changed() => {
                    if changed.is_err() || !*self.liveness.borrow() {
                        self.close_streams(&mut streams, CloseCode::RemoteDisabled).await;
                        return;
                    }
                }
                _ = authorization_poll.tick() => {
                    if !authorization.is_current(&self.state).await {
                        self.close_streams(&mut streams, CloseCode::Unauthorized).await;
                        return;
                    }
                }
                accepted = self.connection.accept_bi() => {
                    match accepted {
                        Ok((mut send, mut recv)) => {
                            if streams.len() >= 128 {
                                let _ = send.reset(CloseCode::ProtocolError.as_u32().into());
                                let _ = recv.stop(CloseCode::ProtocolError.as_u32().into());
                                continue;
                            }
                            streams.spawn(ControlStream::new(send, recv).dispatch(self.state.clone()));
                        }
                        Err(_) => { self.close_streams(&mut streams, CloseCode::ProtocolError).await; return; },
                    }
                }
                _ = streams.join_next(), if !streams.is_empty() => {}
            }
        }
    }

    async fn close_streams(&self, streams: &mut tokio::task::JoinSet<()>, code: CloseCode) {
        self.connection
            .close(code.as_u32().into(), b"remote closed");
        streams.abort_all();
        while streams.join_next().await.is_some() {}
    }
}

pub(crate) struct InnerEndpoint(quinn::Endpoint);

impl InnerEndpoint {
    pub(crate) fn open(
        socket: Arc<vmux_transport::quic::tunnel::TunnelSocket>,
        identity: &SelfSignedIdentity,
    ) -> Result<Self, String> {
        identity.server_endpoint_on(socket).map(Self)
    }

    pub(crate) async fn accept(
        &self,
        state: RemoteState,
        liveness: watch::Receiver<bool>,
        control: quinn::Connection,
    ) {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _ = super::quic_dialer::RemoteDialer::stopped(liveness.clone()) => {
                    control.close(CloseCode::RemoteDisabled.as_u32().into(), b"remote off");
                    self.0.close(CloseCode::RemoteDisabled.as_u32().into(), b"remote off");
                    break;
                }
                _ = control.closed() => {
                    self.0.close(CloseCode::RemoteDisabled.as_u32().into(), b"control closed");
                    break;
                }
                incoming = self.0.accept() => {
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
                            connected = tokio::time::timeout(Duration::from_secs(10), incoming) => match connected {
                                Ok(Ok(connection)) => RemoteConnection::new(connection, state, liveness).serve().await,
                                Ok(Err(error)) => tracing::debug!(%error, "remote quic: handshake failed"),
                                Err(_) => tracing::debug!("remote quic: handshake timed out"),
                            },
                            _ = super::quic_dialer::RemoteDialer::stopped(stopped) => {}
                        }
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
        while connections.join_next().await.is_some() {}
    }
}
