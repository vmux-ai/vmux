use std::fmt::{Display, Formatter, Result as FmtResult};
use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quinn::{AsyncUdpSocket, Connection, ConnectionError, Endpoint as QuinnEndpoint, RecvStream};
use rkyv::rancor;
use rkyv::util::AlignedVec;
use tokio::sync::Mutex;
use tokio::time;
use vmux_api::protocol::{SharedEvent, SharedFailure};
use vmux_transport::framing::{
    Frame, FrameBody, FrameStream, FrameStreamAccept, FrameStreamNext, FrameStreamRoundTrip,
    RoundTripError,
};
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

#[derive(Debug)]
pub(super) enum StreamFrame {
    Event(Box<SharedEvent>),
    Malformed,
    Ended,
    Refused(QuicError),
}

impl From<&Frame> for StreamFrame {
    fn from(frame: &Frame) -> Self {
        let Ok(FrameBody(body)) = FrameBody::try_from((frame, MessageType::SESSION_EVENT)) else {
            return Self::Malformed;
        };
        let mut aligned = AlignedVec::<16>::with_capacity(body.len());
        aligned.extend_from_slice(body);
        rkyv::from_bytes::<SharedEvent, rancor::Error>(&aligned)
            .map_or(Self::Malformed, |event| Self::Event(Box::new(event)))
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
    credential: &'a Mutex<ClientCredential>,
}

struct InnerHandshake<'a> {
    endpoint: &'a Endpoint,
    credential: &'a Mutex<ClientCredential>,
    control: &'a Connection,
}

impl<'a> IntoFuture for InnerHandshake<'a> {
    type Output = Result<(Connection, QuinnEndpoint), QuicError>;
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
                credential: self.credential.lock().await.clone(),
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
            if let Some(device_token) = accepted.device_token {
                *self.credential.lock().await = ClientCredential::Device(device_token);
            }
            Ok((connection, inner_endpoint))
        })
    }
}

type DialFuture<'a> = Pin<Box<dyn Future<Output = Result<Dialled, QuicError>> + Send + 'a>>;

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
                let (connection, inner_endpoint) = match inner {
                    Ok(pair) => pair,
                    Err(error) => {
                        control.close(u32::from(CloseCode::Normal).into(), b"dial-failed");
                        return Err(error);
                    }
                };
                Ok(Dialled {
                    connection,
                    control,
                    _relay: relay_endpoint,
                    _inner: inner_endpoint,
                })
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

#[derive(Clone)]
pub(crate) struct QuicSession {
    endpoint: Endpoint,
    pub(super) credential: Arc<Mutex<ClientCredential>>,
    pub(super) connection: Arc<Mutex<Option<Dialled>>>,
    pub(super) sealed: Arc<AtomicBool>,
    pub(super) credentials: Credentials,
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
        Ok(Self {
            endpoint,
            credential: Arc::new(Mutex::new(credential)),
            connection: Arc::new(Mutex::new(None)),
            sealed: Arc::new(AtomicBool::new(false)),
            credentials,
        })
    }
}

impl From<&QuicSession> for bool {
    fn from(session: &QuicSession) -> Self {
        session.sealed.store(true, Ordering::Release);
        if let Ok(mut slot) = session.connection.try_lock()
            && let Some(dialled) = slot.take()
        {
            dialled
                .connection
                .close(u32::from(CloseCode::Normal).into(), b"replaced");
            dialled
                .control
                .close(u32::from(CloseCode::Normal).into(), b"replaced");
            return true;
        }
        false
    }
}

pub(super) type ConnectedFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Connection, QuicError>> + Send + 'a>>;

impl<'a> From<&'a QuicSession> for ConnectedFuture<'a> {
    fn from(session: &'a QuicSession) -> Self {
        Box::pin(async move {
            let close_dialled = |dialled: Dialled, reason: &[u8]| {
                dialled
                    .connection
                    .close(u32::from(CloseCode::Normal).into(), reason);
                dialled
                    .control
                    .close(u32::from(CloseCode::Normal).into(), reason);
            };
            if session.sealed.load(Ordering::Acquire) {
                return Err(QuicError::Closed);
            }
            let mut slot = session.connection.lock().await;
            if session.sealed.load(Ordering::Acquire) {
                if let Some(existing) = slot.take() {
                    close_dialled(existing, b"replaced");
                }
                return Err(QuicError::Closed);
            }
            if let Some(existing) = slot.as_ref()
                && existing.connection.close_reason().is_none()
                && existing.control.close_reason().is_none()
            {
                return Ok(existing.connection.clone());
            }
            if let Some(stale) = slot.take() {
                close_dialled(stale, b"reconnect");
            }
            let dialled = DialFuture::from(Handshake {
                endpoint: &session.endpoint,
                credential: &session.credential,
            })
            .await?;
            if session.sealed.load(Ordering::Acquire) {
                close_dialled(dialled, b"replaced");
                return Err(QuicError::Closed);
            }
            let connection = dialled.connection.clone();
            *slot = Some(dialled);
            Ok(connection)
        })
    }
}

pub(super) type PairedCredentialsFuture<'a> =
    Pin<Box<dyn Future<Output = Option<Credentials>> + Send + 'a>>;

impl<'a> From<&'a QuicSession> for PairedCredentialsFuture<'a> {
    fn from(session: &'a QuicSession) -> Self {
        Box::pin(async move {
            let credential = session.credential.lock().await.clone();
            if !matches!(credential, ClientCredential::Device(_)) {
                return None;
            }
            let mut credentials = session.credentials.clone();
            credentials.credential = Some(credential);
            Some(credentials)
        })
    }
}

pub(crate) struct Subscription {
    pub(super) connection: Connection,
    pub(super) recv: RecvStream,
    pub(super) opened: bool,
}

impl From<&mut Subscription> for bool {
    fn from(subscription: &mut Subscription) -> Self {
        subscription
            .recv
            .stop(u32::from(CloseCode::Normal).into())
            .is_ok()
    }
}

pub(super) type NextFrameFuture<'a> = Pin<Box<dyn Future<Output = StreamFrame> + Send + 'a>>;

impl<'a> From<&'a mut Subscription> for NextFrameFuture<'a> {
    fn from(subscription: &'a mut Subscription) -> Self {
        Box::pin(async move {
            let frame = if subscription.opened {
                match (FrameStreamNext {
                    stream: FrameStream::CONTROL,
                    reader: &mut subscription.recv,
                })
                .await
                {
                    Ok(Some(frame)) => frame,
                    Ok(None) => return StreamFrame::Ended,
                    Err(_) => {
                        return if subscription.connection.close_reason().is_some() {
                            StreamFrame::Refused(QuicError::from(&subscription.connection))
                        } else {
                            StreamFrame::Ended
                        };
                    }
                }
            } else {
                subscription.opened = true;
                match (FrameStreamAccept {
                    stream: FrameStream::CONTROL,
                    reader: &mut subscription.recv,
                })
                .await
                {
                    Ok(frame) => frame,
                    Err(_) => {
                        return if subscription.connection.close_reason().is_some() {
                            StreamFrame::Refused(QuicError::from(&subscription.connection))
                        } else {
                            StreamFrame::Ended
                        };
                    }
                }
            };
            StreamFrame::from(&frame)
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::runtime::Builder;
    use tokio::task;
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
    fn sealing_while_connection_mutex_is_held_refuses_new_connections_and_drains() {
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
            let held = session.connection.lock().await;
            let _ = bool::from(&session);
            assert!(session.sealed.load(Ordering::Acquire));

            let drain_session = session.clone();
            let drain = tokio::spawn(async move {
                drain_session.sealed.store(true, Ordering::Release);
                if let Some(dialled) = drain_session.connection.lock().await.take() {
                    dialled
                        .connection
                        .close(u32::from(CloseCode::Normal).into(), b"replaced");
                    dialled
                        .control
                        .close(u32::from(CloseCode::Normal).into(), b"replaced");
                }
            });
            task::yield_now().await;
            assert!(!drain.is_finished());

            drop(held);
            drain.await.unwrap();

            assert!(matches!(
                ConnectedFuture::from(&session).await,
                Err(QuicError::Closed)
            ));
            assert!(session.connection.lock().await.is_none());
        });
    }

    #[test]
    fn malformed_session_event_frame_is_distinct_from_clean_end() {
        let wrong_type = Frame {
            message_type: MessageType::CONTROL_RESPONSE,
            body: vec![1, 2, 3],
        };
        assert!(matches!(
            StreamFrame::from(&wrong_type),
            StreamFrame::Malformed
        ));

        let invalid_payload = Frame {
            message_type: MessageType::SESSION_EVENT,
            body: vec![0xff, 0x00, 0x13],
        };
        assert!(matches!(
            StreamFrame::from(&invalid_payload),
            StreamFrame::Malformed
        ));
    }
}
