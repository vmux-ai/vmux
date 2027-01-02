use std::fmt::{Display, Formatter, Result as FmtResult};
use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quinn::{AsyncUdpSocket, Connection, ConnectionError, Endpoint as QuinnEndpoint};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time;
use vmux_api::protocol::SharedFailure;
use vmux_transport::framing::{FrameStream, FrameStreamRoundTrip, RoundTripError};
use vmux_transport::quic::endpoint::{QuicAddress, QuicClientEndpoint, Trust};
use vmux_transport::quic::tunnel::{RelayedPeerAddr, TunnelSocket};
use vmux_transport::quic::{
    Accepted, ClientSetup, CloseCode, MessageType, RelaySetup, SessionAccepted,
};
use vmux_transport::{ClientCredential, DeviceId, PeerRole};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::rpc::ApiError;
use crate::client::credentials::Credentials;

#[derive(Debug)]
pub(super) enum QuicError {
    Unauthorized,
    RemoteDisabled,
    Refused(SharedFailure),
    Closed,
    Transport(String),
}

impl Display for QuicError {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Unauthorized => f.write_str(&translate("mobile-error-pairing-expired")),
            Self::RemoteDisabled => f.write_str(&translate("mobile-error-remote-disabled")),
            Self::Refused(SharedFailure::NotFound) => {
                f.write_str(&translate("mobile-error-session-gone"))
            }
            Self::Refused(SharedFailure::NoDesktop) => {
                f.write_str(&translate("mobile-error-no-desktop"))
            }
            Self::Refused(_) => f.write_str(&translate("mobile-error-refused")),
            Self::Closed => f.write_str(&translate("mobile-error-connection-closed")),
            Self::Transport(message) => f.write_str(message),
        }
    }
}

impl From<u64> for QuicError {
    fn from(code: u64) -> Self {
        match u32::try_from(code)
            .ok()
            .and_then(|value| CloseCode::try_from(value).ok())
        {
            Some(CloseCode::Unauthorized) => Self::Unauthorized,
            Some(CloseCode::RemoteDisabled) => Self::RemoteDisabled,
            _ => Self::Transport(translate("mobile-error-connection-closed")),
        }
    }
}

impl From<&ConnectionError> for QuicError {
    fn from(error: &ConnectionError) -> Self {
        match error {
            ConnectionError::ApplicationClosed(closed) => {
                Self::from(closed.error_code.into_inner())
            }
            other => Self::Transport(other.to_string()),
        }
    }
}

impl From<&Connection> for QuicError {
    fn from(connection: &Connection) -> Self {
        match connection.close_reason() {
            Some(ConnectionError::ApplicationClosed(closed)) => {
                Self::from(closed.error_code.into_inner())
            }
            Some(other) => Self::Transport(other.to_string()),
            None => Self::Transport(translate("mobile-error-connection-dropped")),
        }
    }
}

impl From<(&Connection, RoundTripError)> for QuicError {
    fn from((connection, error): (&Connection, RoundTripError)) -> Self {
        match error {
            RoundTripError::Receive(_) => Self::from(connection),
            other => Self::Transport(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Endpoint {
    pub(crate) address: String,
    pub(crate) relay_token: String,
    pub(crate) credential: ClientCredential,
    pub(crate) client_id: DeviceId,
    pub(crate) fingerprint: String,
    pub(crate) desktop: DeviceId,
}

pub(super) struct Dialled {
    pub(super) connection: Connection,
    pub(super) control: Connection,
    _relay: QuinnEndpoint,
    _inner: QuinnEndpoint,
}

struct Handshake<'a> {
    endpoint: &'a Endpoint,
    credential: &'a ClientCredential,
}

struct InnerHandshake<'a> {
    endpoint: &'a Endpoint,
    credential: &'a ClientCredential,
    control: &'a Connection,
}

impl<'a> IntoFuture for InnerHandshake<'a> {
    type Output = Result<(Connection, QuinnEndpoint, Option<String>), QuicError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let relay_setup = RelaySetup {
                device_id: self.endpoint.desktop.clone(),
                role: PeerRole::Client,
                token: self.endpoint.relay_token.clone(),
            };
            let _: Accepted = FrameStreamRoundTrip {
                stream: FrameStream::SETUP,
                connection: self.control,
                request_type: MessageType::RELAY_SETUP,
                request: &relay_setup,
                response_type: MessageType::RELAY_ACCEPTED,
                response: PhantomData,
            }
            .await
            .map_err(|error| QuicError::from((self.control, error)))?;
            let inner_trust = Trust::Desktop {
                fingerprint: self.endpoint.fingerprint.clone(),
            };
            let inner_endpoint = QuicClientEndpoint::try_from((
                &inner_trust,
                Arc::new(TunnelSocket::from(self.control.clone())) as Arc<dyn AsyncUdpSocket>,
            ))
            .map_err(|error| QuicError::Transport(error.to_string()))?
            .0;
            let connection = inner_endpoint
                .connect(
                    RelayedPeerAddr::from(TunnelSocket::DESKTOP_TAG).0,
                    "desktop",
                )
                .map_err(|error| QuicError::Transport(error.to_string()))?
                .await
                .map_err(|error| QuicError::from(&error))?;
            let client_setup = ClientSetup {
                client_id: self.endpoint.client_id.clone(),
                credential: self.credential.clone(),
            };
            let accepted: SessionAccepted = FrameStreamRoundTrip {
                stream: FrameStream::SETUP,
                connection: &connection,
                request_type: MessageType::CLIENT_SETUP,
                request: &client_setup,
                response_type: MessageType::SESSION_ACCEPTED,
                response: PhantomData,
            }
            .await
            .map_err(|error| QuicError::from((&connection, error)))?;
            Ok((connection, inner_endpoint, accepted.device_token))
        })
    }
}

type DialFuture<'a> =
    Pin<Box<dyn Future<Output = Result<(Dialled, Option<String>), QuicError>> + Send + 'a>>;

impl<'a> From<Handshake<'a>> for DialFuture<'a> {
    fn from(handshake: Handshake<'a>) -> Self {
        Box::pin(async move {
            const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
            let endpoint = handshake.endpoint;
            let credential = handshake.credential;
            let dial = async {
                let (raw_host, port) = endpoint.address.rsplit_once(':').ok_or_else(|| {
                    QuicError::Transport(translate("mobile-error-address-invalid"))
                })?;
                let host = raw_host.trim_start_matches('[').trim_end_matches(']');
                let port: u16 = port
                    .parse()
                    .map_err(|_| QuicError::Transport(translate("mobile-error-address-no-port")))?;
                let address = QuicAddress { host, port }
                    .await
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                let relay_endpoint = QuicClientEndpoint::try_from((&Trust::Relay, address))
                    .map_err(|error| QuicError::Transport(error.to_string()))?
                    .0;
                let control = relay_endpoint
                    .connect(address, host)
                    .map_err(|error| QuicError::Transport(error.to_string()))?
                    .await
                    .map_err(|error| QuicError::from(&error))?;
                let inner = InnerHandshake {
                    endpoint,
                    credential,
                    control: &control,
                }
                .await;
                let (connection, inner_endpoint, device_token) = match inner {
                    Ok(triple) => triple,
                    Err(error) => {
                        control.close(u32::from(CloseCode::Normal).into(), b"dial-failed");
                        return Err(error);
                    }
                };
                Ok((
                    Dialled {
                        connection,
                        control,
                        _relay: relay_endpoint,
                        _inner: inner_endpoint,
                    },
                    device_token,
                ))
            };
            match time::timeout(DIAL_TIMEOUT, dial).await {
                Ok(result) => result,
                Err(_) => Err(QuicError::Transport(translate_with(
                    "mobile-error-no-answer",
                    &[
                        ("address", TranslationValue::String(&endpoint.address)),
                        (
                            "seconds",
                            TranslationValue::Number(DIAL_TIMEOUT.as_secs() as i64),
                        ),
                    ],
                ))),
            }
        })
    }
}

struct ClosedDialled(Dialled, &'static [u8]);

impl From<ClosedDialled> for () {
    fn from(ClosedDialled(dialled, reason): ClosedDialled) -> Self {
        dialled
            .connection
            .close(u32::from(CloseCode::Normal).into(), reason);
        dialled
            .control
            .close(u32::from(CloseCode::Normal).into(), reason);
    }
}

struct SessionConnect<'a> {
    endpoint: &'a Endpoint,
    credential: &'a mut ClientCredential,
    connection: &'a mut Option<Dialled>,
    sealed: &'a AtomicBool,
}

impl<'a> IntoFuture for SessionConnect<'a> {
    type Output = Result<Connection, QuicError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if self.sealed.load(Ordering::Acquire) {
                if let Some(existing) = self.connection.take() {
                    let () = ClosedDialled(existing, b"replaced").into();
                }
                return Err(QuicError::Closed);
            }
            if let Some(existing) = self.connection.as_ref()
                && existing.connection.close_reason().is_none()
                && existing.control.close_reason().is_none()
            {
                return Ok(existing.connection.clone());
            }
            if let Some(stale) = self.connection.take() {
                let () = ClosedDialled(stale, b"reconnect").into();
            }
            let (dialled, upgraded_token) = DialFuture::from(Handshake {
                endpoint: self.endpoint,
                credential: self.credential,
            })
            .await?;
            if let Some(device_token) = upgraded_token {
                *self.credential = ClientCredential::Device(device_token);
            }
            if self.sealed.load(Ordering::Acquire) {
                let () = ClosedDialled(dialled, b"replaced").into();
                return Err(QuicError::Closed);
            }
            let conn = dialled.connection.clone();
            *self.connection = Some(dialled);
            Ok(conn)
        })
    }
}

struct QuicSessionLoop {
    endpoint: Endpoint,
    credential: ClientCredential,
    credentials: Credentials,
    sealed: Arc<AtomicBool>,
    connect_rx: mpsc::UnboundedReceiver<oneshot::Sender<Result<Connection, QuicError>>>,
    paired_rx: mpsc::UnboundedReceiver<oneshot::Sender<Option<Credentials>>>,
    close_rx: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    reset_rx: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
}

impl IntoFuture for QuicSessionLoop {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            endpoint,
            mut credential,
            credentials,
            sealed,
            mut connect_rx,
            mut paired_rx,
            mut close_rx,
            mut reset_rx,
        } = self;
        Box::pin(async move {
            let mut connection: Option<Dialled> = None;
            loop {
                tokio::select! {
                    biased;
                    Some(reply) = close_rx.recv() => {
                        sealed.store(true, Ordering::Release);
                        if let Some(dialled) = connection.take() {
                            let () = ClosedDialled(dialled, b"replaced").into();
                        }
                        let _ = reply.send(());
                    }
                    Some(reply) = reset_rx.recv() => {
                        if let Some(dialled) = connection.take() {
                            let () = ClosedDialled(dialled, b"suspended").into();
                        }
                        let _ = reply.send(());
                    }
                    Some(reply) = paired_rx.recv() => {
                        let upgraded = matches!(credential, ClientCredential::Device(_)).then(|| {
                            let mut next = credentials.clone();
                            next.credential = Some(credential.clone());
                            next
                        });
                        let _ = reply.send(upgraded);
                    }
                    Some(reply) = connect_rx.recv() => {
                        let outcome = SessionConnect {
                            endpoint: &endpoint,
                            credential: &mut credential,
                            connection: &mut connection,
                            sealed: &sealed,
                        }
                        .await;
                        let _ = reply.send(outcome);
                    }
                    else => break,
                }
            }
            if let Some(dialled) = connection.take() {
                let () = ClosedDialled(dialled, b"replaced").into();
            }
        })
    }
}

#[derive(Clone)]
pub(crate) struct QuicSession {
    connect: mpsc::UnboundedSender<oneshot::Sender<Result<Connection, QuicError>>>,
    paired: mpsc::UnboundedSender<oneshot::Sender<Option<Credentials>>>,
    close: mpsc::UnboundedSender<oneshot::Sender<()>>,
    reset: mpsc::UnboundedSender<oneshot::Sender<()>>,
    pub(super) sealed: Arc<AtomicBool>,
}

impl TryFrom<Credentials> for QuicSession {
    type Error = ApiError;

    fn try_from(credentials: Credentials) -> Result<Self, Self::Error> {
        let Some(endpoint) = Option::<Endpoint>::from(&credentials) else {
            return Err(ApiError::Message(translate(
                "mobile-error-pairing-outdated",
            )));
        };
        let credential = endpoint.credential.clone();
        let sealed = Arc::new(AtomicBool::new(false));
        let (connect, connect_rx) = mpsc::unbounded_channel();
        let (paired, paired_rx) = mpsc::unbounded_channel();
        let (close, close_rx) = mpsc::unbounded_channel();
        let (reset, reset_rx) = mpsc::unbounded_channel();
        if let Ok(handle) = Handle::try_current() {
            handle.spawn(
                QuicSessionLoop {
                    endpoint,
                    credential,
                    credentials,
                    sealed: Arc::clone(&sealed),
                    connect_rx,
                    paired_rx,
                    close_rx,
                    reset_rx,
                }
                .into_future(),
            );
        }
        Ok(Self {
            connect,
            paired,
            close,
            reset,
            sealed,
        })
    }
}

impl From<&QuicSession> for bool {
    fn from(session: &QuicSession) -> Self {
        let was_sealed = session.sealed.swap(true, Ordering::AcqRel);
        let (tx, _rx) = oneshot::channel();
        let _ = session.close.send(tx);
        !was_sealed
    }
}

pub(super) type ConnectedFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Connection, QuicError>> + Send + 'a>>;

impl<'a> From<&'a QuicSession> for ConnectedFuture<'a> {
    fn from(session: &'a QuicSession) -> Self {
        Box::pin(async move {
            if session.sealed.load(Ordering::Acquire) {
                return Err(QuicError::Closed);
            }
            let (reply_tx, reply_rx) = oneshot::channel();
            if session.connect.send(reply_tx).is_err() {
                return Err(QuicError::Closed);
            }
            reply_rx.await.unwrap_or(Err(QuicError::Closed))
        })
    }
}

pub(super) struct CloseSession<'a>(pub(super) &'a QuicSession);

impl<'a> IntoFuture for CloseSession<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            self.0.sealed.store(true, Ordering::Release);
            let (reply_tx, reply_rx) = oneshot::channel();
            if self.0.close.send(reply_tx).is_ok() {
                let _ = reply_rx.await;
            }
        })
    }
}

pub(super) struct ResetSession<'a>(pub(super) &'a QuicSession);

impl<'a> IntoFuture for ResetSession<'a> {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (reply_tx, reply_rx) = oneshot::channel();
            if self.0.reset.send(reply_tx).is_ok() {
                let _ = reply_rx.await;
            }
        })
    }
}

pub(super) type PairedCredentialsFuture<'a> =
    Pin<Box<dyn Future<Output = Option<Credentials>> + Send + 'a>>;

impl<'a> From<&'a QuicSession> for PairedCredentialsFuture<'a> {
    fn from(session: &'a QuicSession) -> Self {
        Box::pin(async move {
            let (reply_tx, reply_rx) = oneshot::channel();
            if session.paired.send(reply_tx).is_err() {
                return None;
            }
            reply_rx.await.ok().flatten()
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::runtime::Builder;
    use vmux_ui::i18n::{CurrentLocale, Locale};

    use super::*;

    #[test]
    fn every_close_code_maps_to_its_own_error() {
        assert!(matches!(
            QuicError::from(u32::from(CloseCode::Unauthorized) as u64),
            QuicError::Unauthorized
        ));
        assert!(matches!(
            QuicError::from(u32::from(CloseCode::RemoteDisabled) as u64),
            QuicError::RemoteDisabled
        ));
        assert!(matches!(QuicError::from(9999), QuicError::Transport(_)));
    }

    #[test]
    fn a_refusal_explains_what_to_do() {
        let _ = CurrentLocale::from(&Locale::from("en-US"));
        assert_eq!(
            QuicError::Refused(SharedFailure::NoDesktop).to_string(),
            "Open the Vmux window on your Mac."
        );
        assert_eq!(
            QuicError::Unauthorized.to_string(),
            "Pairing expired. Scan the QR on your Mac again."
        );
    }

    #[test]
    fn sealing_session_refuses_new_connections_and_drains() {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let credentials = Credentials {
                base_url: "https://127.0.0.1:8787".to_string(),
                relay_token: "relay".to_string(),
                credential: Some(ClientCredential::Pairing("pair".to_string())),
                client_id: DeviceId::from("phone-a"),
                fingerprint: "deadbeef".to_string(),
                device: "mac-a".to_string(),
            };
            let session = QuicSession::try_from(credentials).unwrap();
            let _ = bool::from(&session);
            assert!(session.sealed.load(Ordering::Acquire));

            let drain_session = session.clone();
            let drain = tokio::spawn(async move {
                CloseSession(&drain_session).await;
            });
            drain.await.unwrap();

            assert!(matches!(
                ConnectedFuture::from(&session).await,
                Err(QuicError::Closed)
            ));
            assert!(PairedCredentialsFuture::from(&session).await.is_none());
        });
    }
}
