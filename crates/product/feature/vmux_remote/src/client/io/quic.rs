use std::fmt::{Display, Formatter, Result as FmtResult};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quinn::{Connection, ConnectionError, Endpoint as QuinnEndpoint, RecvStream};
use rkyv::rancor;
use rkyv::util::AlignedVec;
use tokio::sync::Mutex;
use tokio::time;
use vmux_api::protocol::{SharedEvent, SharedFailure, SharedMessage};
use vmux_transport::framing::{Frame, FrameStream, RoundTripError};
use vmux_transport::quic::endpoint::{QuicAddress, Trust};
use vmux_transport::quic::tunnel::TunnelSocket;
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

impl QuicError {
    pub(super) fn from_connection_error(error: &ConnectionError) -> Self {
        match error {
            ConnectionError::ApplicationClosed(closed) => {
                Self::from_close_code(closed.error_code.into_inner())
            }
            other => Self::Transport(other.to_string()),
        }
    }

    pub(super) fn from_close(connection: &Connection) -> Self {
        match connection.close_reason() {
            Some(ConnectionError::ApplicationClosed(closed)) => {
                Self::from_close_code(closed.error_code.into_inner())
            }
            Some(other) => Self::Transport(other.to_string()),
            None => Self::Transport(translate("mobile-error-connection-dropped")),
        }
    }

    fn from_close_code(code: u64) -> Self {
        match u32::try_from(code).ok().and_then(CloseCode::from_u32) {
            Some(CloseCode::Unauthorized) => Self::Unauthorized,
            Some(CloseCode::RemoteDisabled) => Self::RemoteDisabled,
            _ => Self::Transport(translate("mobile-error-connection-closed")),
        }
    }

    fn from_round_trip(connection: &Connection, error: RoundTripError) -> Self {
        match error {
            RoundTripError::Receive(_) => Self::from_close(connection),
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
        let Ok(body) = frame.body_of(MessageType::SESSION_EVENT) else {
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

struct Dialled {
    connection: Connection,
    control: Connection,
    _relay: QuinnEndpoint,
    _inner: QuinnEndpoint,
}

impl Dialled {
    const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

    fn close_with(self, reason: &[u8]) {
        self.connection
            .close(CloseCode::Normal.as_u32().into(), reason);
        self.control
            .close(CloseCode::Normal.as_u32().into(), reason);
    }

    async fn open(
        endpoint: &Endpoint,
        credential: &Mutex<ClientCredential>,
    ) -> Result<Self, QuicError> {
        match time::timeout(Self::DIAL_TIMEOUT, Self::open_inner(endpoint, credential)).await {
            Ok(result) => result,
            Err(_) => Err(QuicError::Transport(translate_with(
                "mobile-error-no-answer",
                &[
                    ("address", TranslationValue::String(&endpoint.address)),
                    (
                        "seconds",
                        TranslationValue::Number(Self::DIAL_TIMEOUT.as_secs() as i64),
                    ),
                ],
            ))),
        }
    }

    async fn open_inner(
        endpoint: &Endpoint,
        credential: &Mutex<ClientCredential>,
    ) -> Result<Self, QuicError> {
        let (raw_host, port) = endpoint
            .address
            .rsplit_once(':')
            .ok_or_else(|| QuicError::Transport(translate("mobile-error-address-invalid")))?;
        let host = raw_host.trim_start_matches('[').trim_end_matches(']');
        let port: u16 = port
            .parse()
            .map_err(|_| QuicError::Transport(translate("mobile-error-address-no-port")))?;
        let address = QuicAddress::resolve_preferring_ipv4(host, port)
            .await
            .map_err(|error| QuicError::Transport(error.to_string()))?;
        let relay_endpoint = Trust::Relay
            .endpoint(address)
            .map_err(|error| QuicError::Transport(error.to_string()))?;
        let control = relay_endpoint
            .connect(address, host)
            .map_err(|error| QuicError::Transport(error.to_string()))?
            .await
            .map_err(|error| QuicError::from_connection_error(&error))?;
        let handshake = Handshake {
            endpoint,
            credential,
        };
        let inner = async {
            handshake.relay(&control).await?;
            let tunnel = TunnelSocket::new(control.clone());
            let inner_endpoint = Trust::Desktop {
                fingerprint: endpoint.fingerprint.clone(),
            }
            .endpoint_on(tunnel)
            .map_err(|error| QuicError::Transport(error.to_string()))?;
            let connection = inner_endpoint
                .connect(
                    TunnelSocket::relayed_peer(TunnelSocket::DESKTOP_TAG),
                    "desktop",
                )
                .map_err(|error| QuicError::Transport(error.to_string()))?
                .await
                .map_err(|error| QuicError::from_connection_error(&error))?;
            handshake.desktop(&connection).await?;
            Ok((connection, inner_endpoint))
        }
        .await;
        let (connection, inner_endpoint) = match inner {
            Ok(pair) => pair,
            Err(error) => {
                control.close(CloseCode::Normal.as_u32().into(), b"dial-failed");
                return Err(error);
            }
        };
        Ok(Self {
            connection,
            control,
            _relay: relay_endpoint,
            _inner: inner_endpoint,
        })
    }
}

struct Handshake<'a> {
    endpoint: &'a Endpoint,
    credential: &'a Mutex<ClientCredential>,
}

impl Handshake<'_> {
    async fn relay(&self, control: &Connection) -> Result<(), QuicError> {
        let setup = RelaySetup {
            device_id: self.endpoint.desktop.clone(),
            role: PeerRole::Client,
            token: self.endpoint.relay_token.clone(),
        };
        let _: Accepted = FrameStream::SETUP
            .round_trip_json(
                control,
                MessageType::RELAY_SETUP,
                &setup,
                MessageType::RELAY_ACCEPTED,
            )
            .await
            .map_err(|error| QuicError::from_round_trip(control, error))?;
        Ok(())
    }

    async fn desktop(&self, connection: &Connection) -> Result<(), QuicError> {
        let setup = ClientSetup {
            client_id: self.endpoint.client_id.clone(),
            credential: self.credential.lock().await.clone(),
        };
        let accepted: SessionAccepted = FrameStream::SETUP
            .round_trip_json(
                connection,
                MessageType::CLIENT_SETUP,
                &setup,
                MessageType::SESSION_ACCEPTED,
            )
            .await
            .map_err(|error| QuicError::from_round_trip(connection, error))?;
        if let Some(device_token) = accepted.device_token {
            *self.credential.lock().await = ClientCredential::Device(device_token);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct QuicSession {
    endpoint: Endpoint,
    credential: Arc<Mutex<ClientCredential>>,
    connection: Arc<Mutex<Option<Dialled>>>,
    sealed: Arc<AtomicBool>,
    credentials: Credentials,
}

impl QuicSession {
    pub(crate) fn new(credentials: Credentials) -> Result<Self, ApiError> {
        let Some(endpoint) = credentials.endpoint() else {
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

    pub(crate) fn seal(&self) {
        self.sealed.store(true, Ordering::Release);
        if let Ok(mut slot) = self.connection.try_lock()
            && let Some(dialled) = slot.take()
        {
            dialled.close_with(b"replaced");
        }
    }

    pub(super) async fn close_and_drain(&self) {
        self.sealed.store(true, Ordering::Release);
        let dialled = self.connection.lock().await.take();
        if let Some(dialled) = dialled {
            dialled.close_with(b"replaced");
        }
    }

    pub(super) async fn reset(&self) {
        let dialled = self.connection.lock().await.take();
        if let Some(dialled) = dialled {
            dialled.close_with(b"suspended");
        }
    }

    pub(super) async fn paired_credentials(&self) -> Option<Credentials> {
        let credential = self.credential.lock().await.clone();
        if !matches!(credential, ClientCredential::Device(_)) {
            return None;
        }
        let mut credentials = self.credentials.clone();
        credentials.credential = Some(credential);
        Some(credentials)
    }

    pub(super) async fn connected(&self) -> Result<Connection, QuicError> {
        if self.sealed.load(Ordering::Acquire) {
            return Err(QuicError::Closed);
        }
        let mut slot = self.connection.lock().await;
        if self.sealed.load(Ordering::Acquire) {
            if let Some(existing) = slot.take() {
                existing.close_with(b"replaced");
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
            stale.close_with(b"reconnect");
        }
        let dialled = Dialled::open(&self.endpoint, &self.credential).await?;
        if self.sealed.load(Ordering::Acquire) {
            dialled.close_with(b"replaced");
            return Err(QuicError::Closed);
        }
        let connection = dialled.connection.clone();
        *slot = Some(dialled);
        Ok(connection)
    }

    pub(super) async fn subscribe(&self, sid: &str) -> Result<Subscription, ApiError> {
        let connection = self.connected().await?;
        Subscription::open(connection, sid)
            .await
            .map_err(Into::into)
    }
}

pub(crate) struct Subscription {
    connection: Connection,
    recv: RecvStream,
    opened: bool,
}

impl Subscription {
    async fn open(connection: Connection, sid: &str) -> Result<Self, QuicError> {
        let sid = sid.to_string();
        time::timeout(Duration::from_secs(15), async {
            let (mut send, recv) = connection
                .open_bi()
                .await
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            let request = SharedMessage::AgentAttach { sid };
            let body = rkyv::to_bytes::<rancor::Error>(&request)
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            let frame = Frame::new(MessageType::SESSION_EVENTS, body.to_vec());
            FrameStream::CONTROL
                .open(&mut send, &frame)
                .await
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            send.finish()
                .map_err(|error| QuicError::Transport(error.to_string()))?;
            Ok(Self {
                connection,
                recv,
                opened: false,
            })
        })
        .await
        .map_err(|_| QuicError::Transport("remote subscribe timed out".to_string()))?
    }

    pub(super) fn stop(&mut self) {
        let _ = self.recv.stop(CloseCode::Normal.as_u32().into());
    }

    pub(super) async fn next_frame(&mut self) -> StreamFrame {
        let frame = if self.opened {
            match FrameStream::CONTROL.next(&mut self.recv).await {
                Ok(Some(frame)) => frame,
                Ok(None) => return StreamFrame::Ended,
                Err(_) => return self.read_failure(),
            }
        } else {
            self.opened = true;
            match FrameStream::CONTROL.accept(&mut self.recv).await {
                Ok(frame) => frame,
                Err(_) => return self.read_failure(),
            }
        };
        StreamFrame::from(&frame)
    }

    fn read_failure(&self) -> StreamFrame {
        if self.connection.close_reason().is_some() {
            return StreamFrame::Refused(QuicError::from_close(&self.connection));
        }
        StreamFrame::Ended
    }
}

#[cfg(test)]
mod tests {
    use tokio::runtime::Builder;
    use tokio::task;
    use vmux_ui::i18n::Locale;

    use super::*;

    #[test]
    fn every_close_code_maps_to_its_own_error() {
        assert!(matches!(
            QuicError::from_close_code(CloseCode::Unauthorized.as_u32() as u64),
            QuicError::Unauthorized
        ));
        assert!(matches!(
            QuicError::from_close_code(CloseCode::RemoteDisabled.as_u32() as u64),
            QuicError::RemoteDisabled
        ));
        assert!(matches!(
            QuicError::from_close_code(9999),
            QuicError::Transport(_)
        ));
    }

    #[test]
    fn a_refusal_explains_what_to_do() {
        Locale::from("en-US").make_current();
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
                client_id: DeviceId::new("phone-a"),
                fingerprint: "deadbeef".to_string(),
                device: "mac-a".to_string(),
            };
            let session = QuicSession::new(credentials).unwrap();
            let held = session.connection.lock().await;
            session.seal();
            assert!(session.sealed.load(Ordering::Acquire));

            let drain_session = session.clone();
            let drain = tokio::spawn(async move {
                drain_session.close_and_drain().await;
            });
            task::yield_now().await;
            assert!(!drain.is_finished());

            drop(held);
            drain.await.unwrap();

            assert!(matches!(session.connected().await, Err(QuicError::Closed)));
            assert!(session.connection.lock().await.is_none());
        });
    }

    #[test]
    fn malformed_session_event_frame_is_distinct_from_clean_end() {
        let wrong_type = Frame::new(MessageType::CONTROL_RESPONSE, vec![1, 2, 3]);
        assert!(matches!(
            StreamFrame::from(&wrong_type),
            StreamFrame::Malformed
        ));

        let invalid_payload = Frame::new(MessageType::SESSION_EVENT, vec![0xff, 0x00, 0x13]);
        assert!(matches!(
            StreamFrame::from(&invalid_payload),
            StreamFrame::Malformed
        ));
    }
}
