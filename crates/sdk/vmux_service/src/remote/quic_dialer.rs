use std::future::{Future, IntoFuture};
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, Instant};

use tokio::sync::watch;
use tokio::time;
use vmux_ecs::time::{BackoffPolicy, NextBackoff};
use vmux_transport::framing::{FrameStream, FrameStreamRoundTrip, RoundTripError};
use vmux_transport::quic::endpoint::{QuicAddress, QuicClientEndpoint, SelfSignedIdentity, Trust};
use vmux_transport::quic::tunnel::{TunnelMtu, TunnelSocket};
use vmux_transport::quic::{Accepted, CloseCode, MessageType, RelaySetup};
use vmux_transport::{DeviceId, PeerRole};

use super::pairing::Relay;
use super::quic::session::{RegistrationLease, UnentitledMarked};
use super::quic::{AcceptEndpointFn, InnerEndpoint, RemoteState};
use crate::RemotePaths;
use crate::storage::file::{
    PrivateFileWritten, RemoteFileRemoved, RemoteFileText, RemoteFileWritten,
};
use crate::storage::pairing::RelayStorage;

const MIN_BUDGET: usize = 1200 + 64;
const STABLE_SESSION: Duration = Duration::from_secs(60);
const BACKOFF_POLICY: BackoffPolicy = BackoffPolicy {
    initial: Duration::from_secs(1),
    max: Duration::from_secs(30),
    max_attempts: None,
    jitter_bps: 0,
};

pub(crate) struct RemoteDialer {
    pub(crate) state: RemoteState,
    pub(crate) liveness: watch::Receiver<bool>,
}

impl IntoFuture for RemoteDialer {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let _ = ReleasedRegistration::from(RemotePaths::default().relay_registration.as_path());
            let mut backoff = Backoff::default();
            loop {
                if !*self.liveness.borrow() {
                    return;
                }
                let ended = match LoadedIdentity::try_from(&IdentityStore(RemotePaths::default())) {
                    Err(error) => SessionEnd::Unregistered(format!("desktop identity: {error}")),
                    Ok(LoadedIdentity(identity)) => {
                        let opened = tokio::select! {
                            result = OpenRegistration {
                                device_id: &self.state.device_id,
                                token: &self.state.relay_token,
                            } => result,
                            _ = RemoteStopped(self.liveness.clone()) => {
                                Err(SessionEnd::Unregistered("remote admission closed".into()))
                            }
                        };
                        match opened {
                            Ok(registration) => {
                                ServeRegistration {
                                    registration,
                                    state: &self.state,
                                    identity: &identity,
                                    liveness: &self.liveness,
                                }
                                .await
                            }
                            Err(ended) => ended,
                        }
                    }
                };
                let _ = ReportedSessionEnd::from(&ended);
                if matches!(ended, SessionEnd::Unentitled) {
                    let _ = UnentitledMarked::from(&self.state.sessions);
                    return;
                }
                if !*self.liveness.borrow() {
                    return;
                }
                let delay = NextBackoffDelay::from((&mut backoff, &ended)).0;
                tokio::select! {
                    _ = time::sleep(delay) => {},
                    _ = RemoteStopped(self.liveness.clone()) => return,
                }
            }
        })
    }
}

pub(crate) struct RemoteStopped(pub(crate) watch::Receiver<bool>);

impl IntoFuture for RemoteStopped {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            while *self.0.borrow() {
                if self.0.changed().await.is_err() {
                    return;
                }
            }
        })
    }
}

struct ReleasedRegistration;

impl From<&Path> for ReleasedRegistration {
    fn from(path: &Path) -> Self {
        match RemoteFileRemoved::try_from(path) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                %error,
                path = %path.display(),
                "remote quic: the relay registration could not be cleared"
            ),
        }
        Self
    }
}

struct Registration {
    control: quinn::Connection,
    _registered: RegisteredDevice,
    since: Instant,
}

impl From<(Registration, String)> for SessionEnd {
    fn from((registration, reason): (Registration, String)) -> Self {
        registration
            .control
            .close(u32::from(CloseCode::Normal).into(), b"session-ended");
        Self::Registered {
            held: registration.since.elapsed(),
            reason,
        }
    }
}

struct OpenRegistration<'a> {
    device_id: &'a DeviceId,
    token: &'a str,
}

impl<'a> IntoFuture for OpenRegistration<'a> {
    type Output = Result<Registration, SessionEnd>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<Registration, SessionEnd>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let relay = RelayStorage::default().0;
            let control = RelayDialer(&relay).await?;
            RelayRegistrationRequest {
                control: &control,
                device_id: self.device_id,
                token: self.token,
            }
            .await?;
            let registered = RegisteredDevice::try_from(self.device_id).map_err(|error| {
                SessionEnd::Unregistered(format!("persist relay registration: {error}"))
            })?;
            tracing::info!(device_id = %self.device_id.as_ref(), relay = %relay.as_ref(), "remote quic: registered with the relay");
            Ok(Registration {
                control,
                _registered: registered,
                since: Instant::now(),
            })
        })
    }
}

struct ServeRegistration<'a> {
    registration: Registration,
    state: &'a RemoteState,
    identity: &'a SelfSignedIdentity,
    liveness: &'a watch::Receiver<bool>,
}

impl<'a> IntoFuture for ServeRegistration<'a> {
    type Output = SessionEnd;
    type IntoFuture = Pin<Box<dyn Future<Output = SessionEnd> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let socket = TunnelSocket::from(self.registration.control.clone());
            let Some(budget) = TunnelMtu::from(&socket).0 else {
                return SessionEnd::from((
                    self.registration,
                    "the relay refused datagrams, so no packet can be tunnelled".to_string(),
                ));
            };
            if budget < MIN_BUDGET {
                return SessionEnd::from((
                    self.registration,
                    format!(
                        "the path to the relay carries {budget} bytes, below the {MIN_BUDGET} a QUIC handshake needs"
                    ),
                ));
            }
            let inner = match InnerEndpoint::try_from((socket.into(), self.identity)) {
                Ok(inner) => inner,
                Err(error) => return SessionEnd::from((self.registration, error)),
            };
            let _registration = RegistrationLease::from(&self.state.sessions);
            AcceptEndpointFn::from(&inner)(
                self.state.clone(),
                self.liveness.clone(),
                self.registration.control.clone(),
            )
            .await;
            let reason = format!(
                "control connection closed: {:?}",
                self.registration.control.close_reason()
            );
            SessionEnd::from((self.registration, reason))
        })
    }
}

struct RelayRegistrationRequest<'a> {
    control: &'a quinn::Connection,
    device_id: &'a DeviceId,
    token: &'a str,
}

impl<'a> IntoFuture for RelayRegistrationRequest<'a> {
    type Output = Result<(), SessionEnd>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<(), SessionEnd>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let setup = RelaySetup {
                device_id: self.device_id.clone(),
                role: PeerRole::Desktop,
                token: self.token.to_string(),
            };
            let _: Accepted = FrameStreamRoundTrip {
                stream: FrameStream::SETUP,
                connection: self.control,
                request_type: MessageType::RELAY_SETUP,
                request: &setup,
                response_type: MessageType::RELAY_ACCEPTED,
                response: PhantomData,
            }
            .await
            .map_err(|error| match error {
                RoundTripError::OpenStream(error) => {
                    SessionEnd::Unregistered(format!("relay stream: {error}"))
                }
                RoundTripError::Encode(error) => {
                    SessionEnd::Unregistered(format!("encode setup: {error}"))
                }
                RoundTripError::FrameTooLarge { .. } | RoundTripError::Write(_) => {
                    SessionEnd::Unregistered(format!("write setup: {error}"))
                }
                RoundTripError::Finish(error) => {
                    SessionEnd::Unregistered(format!("finish: {error}"))
                }
                RoundTripError::Receive(error) => {
                    SessionEnd::from((self.control, format!("read acceptance: {error:?}")))
                }
            })?;
            Ok(())
        })
    }
}

struct IdentityStore(RemotePaths);

struct PersistedFingerprint;

impl TryFrom<(&RemotePaths, &str)> for PersistedFingerprint {
    type Error = io::Error;

    fn try_from((paths, fingerprint): (&RemotePaths, &str)) -> io::Result<Self> {
        let path = &paths.fingerprint;
        if RemoteFileText::try_from(path.as_path())
            .is_ok_and(|existing| existing.0.trim() == fingerprint)
        {
            return Ok(Self);
        }
        let _ = RemoteFileWritten::try_from((path.as_path(), fingerprint.as_bytes()))?;
        Ok(Self)
    }
}

struct LoadedIdentity(SelfSignedIdentity);

impl TryFrom<&IdentityStore> for LoadedIdentity {
    type Error = io::Error;

    fn try_from(store: &IdentityStore) -> io::Result<Self> {
        let cert_path = &store.0.certificate;
        let key_path = &store.0.key;
        if let (Ok(RemoteFileText(certificate_pem)), Ok(RemoteFileText(private_key_pem))) = (
            RemoteFileText::try_from(cert_path.as_path()),
            RemoteFileText::try_from(key_path.as_path()),
        ) && !certificate_pem.trim().is_empty()
            && !private_key_pem.trim().is_empty()
        {
            let identity = SelfSignedIdentity::try_from((certificate_pem, private_key_pem))
                .map_err(io::Error::other)?;
            let _ = PersistedFingerprint::try_from((&store.0, identity.fingerprint.as_str()))?;
            return Ok(Self(identity));
        }
        let identity =
            SelfSignedIdentity::try_from(vec!["localhost".to_string(), "127.0.0.1".to_string()])
                .map_err(io::Error::other)?;
        let _ = RemoteFileWritten::try_from((
            cert_path.as_path(),
            identity.certificate_pem.as_bytes(),
        ))?;
        let _ = PrivateFileWritten::try_from((
            key_path.as_path(),
            identity.private_key_pem.as_bytes(),
        ))?;
        let _ = PersistedFingerprint::try_from((&store.0, identity.fingerprint.as_str()))?;
        Ok(Self(identity))
    }
}

struct RelayDialer<'a>(&'a Relay);

impl<'a> IntoFuture for RelayDialer<'a> {
    type Output = Result<quinn::Connection, SessionEnd>;
    type IntoFuture =
        Pin<Box<dyn Future<Output = Result<quinn::Connection, SessionEnd>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let parsed = url::Url::parse(self.0.as_ref())
                .map_err(|error| SessionEnd::Unregistered(format!("relay url: {error}")))?;
            let raw_host = parsed
                .host_str()
                .ok_or_else(|| SessionEnd::Unregistered("relay url has no host".to_string()))?;
            let server_name = raw_host.trim_matches(['[', ']']).to_string();
            let port = parsed.port().unwrap_or(443);
            let address = QuicAddress {
                host: &server_name,
                port,
            }
            .await
            .map_err(|error| SessionEnd::Unregistered(error.to_string()))?;
            let endpoint = QuicClientEndpoint::try_from((&Trust::Relay, address))
                .map_err(|error| {
                    SessionEnd::Unregistered(format!("relay client endpoint: {error}"))
                })?
                .0;
            let connecting = endpoint.connect(address, &server_name).map_err(|error| {
                SessionEnd::Unregistered(format!(
                    "relay dial {} at {address}: {error}",
                    self.0.as_ref()
                ))
            })?;
            connecting.await.map_err(|error| {
                SessionEnd::Unregistered(format!(
                    "relay connect {} at {address}: {error}",
                    self.0.as_ref()
                ))
            })
        })
    }
}

enum SessionEnd {
    Unentitled,
    Unregistered(String),
    Registered { held: Duration, reason: String },
}

impl From<(&quinn::Connection, String)> for SessionEnd {
    fn from((control, fallback): (&quinn::Connection, String)) -> Self {
        if let Some(quinn::ConnectionError::ApplicationClosed(frame)) = control.close_reason()
            && u32::try_from(frame.error_code.into_inner())
                .ok()
                .and_then(|value| CloseCode::try_from(value).ok())
                == Some(CloseCode::Unentitled)
        {
            return Self::Unentitled;
        }
        Self::Unregistered(fallback)
    }
}

struct ReportedSessionEnd;

impl From<&SessionEnd> for ReportedSessionEnd {
    fn from(ended: &SessionEnd) -> Self {
        match ended {
            SessionEnd::Unentitled => {
                tracing::warn!(
                    "remote quic: relay refused registration because the account is not entitled"
                );
            }
            SessionEnd::Unregistered(reason) => {
                tracing::warn!(reason = %reason, "remote quic: could not register with the relay");
            }
            SessionEnd::Registered { held, reason } => tracing::warn!(
                held_secs = held.as_secs(),
                reason = %reason,
                "remote quic: relay session ended"
            ),
        }
        Self
    }
}

struct Backoff {
    policy: BackoffPolicy,
    attempts: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            policy: BACKOFF_POLICY,
            attempts: 0,
        }
    }
}

struct NextBackoffDelay(Duration);

impl From<(&mut Backoff, &SessionEnd)> for NextBackoffDelay {
    fn from((backoff, ended): (&mut Backoff, &SessionEnd)) -> Self {
        if matches!(ended, SessionEnd::Registered { held, .. } if *held >= STABLE_SESSION) {
            backoff.attempts = 0;
        }
        Self(
            NextBackoff::from((backoff.policy, &mut backoff.attempts))
                .0
                .unwrap_or(backoff.policy.max),
        )
    }
}

struct RegisteredDevice {
    path: PathBuf,
}

impl TryFrom<&DeviceId> for RegisteredDevice {
    type Error = io::Error;

    fn try_from(device_id: &DeviceId) -> io::Result<Self> {
        let path = RemotePaths::default().relay_registration;
        let _ = PrivateFileWritten::try_from((path.as_path(), device_id.as_ref().as_bytes()))?;
        Ok(Self { path })
    }
}

impl Drop for RegisteredDevice {
    fn drop(&mut self) {
        let _ = ReleasedRegistration::from(self.path.as_path());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::future;
    use std::net::Ipv4Addr;

    use tokio::sync::oneshot;
    use vmux_transport::framing::FrameStreamAccept;
    use vmux_transport::quic::endpoint::QuicServerEndpoint;

    use super::*;

    impl SessionEnd {
        fn never_connected() -> Self {
            Self::Unregistered("relay connect https://localhost:8788 at [::1]:8788".to_string())
        }

        fn held_for(held: Duration) -> Self {
            Self::Registered {
                held,
                reason: "control connection closed".to_string(),
            }
        }
    }

    impl Backoff {
        fn delays(ended: impl Fn() -> SessionEnd, rounds: usize) -> Vec<u64> {
            let mut backoff = Self::default();
            let mut seconds = Vec::new();
            for _ in 0..rounds {
                seconds.push(NextBackoffDelay::from((&mut backoff, &ended())).0.as_secs());
            }
            seconds
        }
    }

    #[test]
    fn a_relay_that_is_never_reached_widens_up_to_the_cap() {
        assert_eq!(
            Backoff::delays(SessionEnd::never_connected, 8),
            [1, 2, 4, 8, 16, 30, 30, 30]
        );
    }

    #[test]
    fn a_session_that_stood_restarts_the_sequence() {
        let mut backoff = Backoff::default();
        for _ in 0..6 {
            let _ = NextBackoffDelay::from((&mut backoff, &SessionEnd::never_connected()));
        }

        assert_eq!(
            NextBackoffDelay::from((
                &mut backoff,
                &SessionEnd::held_for(Duration::from_secs(12 * 60))
            ))
            .0,
            Duration::from_secs(1)
        );
    }

    #[test]
    fn a_registration_that_flaps_keeps_backing_off() {
        let flapping = || SessionEnd::held_for(Duration::from_millis(200));

        assert_eq!(Backoff::delays(flapping, 4), [1, 2, 4, 8]);
    }

    impl RegisteredDevice {
        fn recorded_at(path: &Path) -> Self {
            fs::write(path, "device-1").expect("write registration");
            Self {
                path: path.to_path_buf(),
            }
        }
    }

    #[test]
    fn the_recorded_registration_does_not_outlive_its_session() {
        let directory = vmux_test::TempDir::new("vmux-svc-dialer-reg").expect("temp dir");
        let path = directory.join("remote-relay-registration");
        let claimed = RegisteredDevice::recorded_at(&path);
        assert!(path.exists());

        drop(claimed);

        assert!(
            !path.exists(),
            "the registration outlived the session that held it"
        );
    }

    #[tokio::test]
    async fn aborting_the_dialer_withdraws_the_registration() {
        let directory = vmux_test::TempDir::new("vmux-svc-dialer-abort").expect("temp dir");
        let path = directory.join("remote-relay-registration");

        let claimed = path.clone();
        let (holding, held) = oneshot::channel();
        let dialer = tokio::spawn(async move {
            let _registered = RegisteredDevice::recorded_at(&claimed);
            let _ = holding.send(());
            future::pending::<()>().await;
        });
        held.await.expect("the dialer registered");
        assert!(path.exists());

        dialer.abort();
        let _ = dialer.await;

        assert!(
            !path.exists(),
            "an aborted dialer left the relay port recorded"
        );
    }

    #[tokio::test]
    async fn registration_distinguishes_unentitled_close_from_retryable_refusals() {
        let identity = SelfSignedIdentity::try_from(vec!["localhost".into()]).expect("self-signed");
        let server = QuicServerEndpoint::try_from((&identity, (Ipv4Addr::LOCALHOST, 0).into()))
            .expect("listen")
            .0;
        let address = server.local_addr().expect("local addr");
        let fingerprint = identity.fingerprint.clone();

        let accept_once = |server: quinn::Endpoint, code: CloseCode| {
            tokio::spawn(async move {
                let incoming = server.accept().await.expect("incoming");
                let connection = incoming.await.expect("connect");
                let (_send, mut recv) = connection.accept_bi().await.expect("bi");
                let _ = FrameStreamAccept {
                    stream: FrameStream::SETUP,
                    reader: &mut recv,
                }
                .await;
                connection.close(u32::from(code).into(), b"refused");
                server.wait_idle().await;
            })
        };

        let server_task = accept_once(server.clone(), CloseCode::Unentitled);
        let trust = Trust::Desktop {
            fingerprint: fingerprint.clone(),
        };
        let client = QuicClientEndpoint::try_from((&trust, address))
            .expect("client")
            .0;
        let control = client
            .connect(address, "localhost")
            .expect("dial")
            .await
            .expect("connect");
        let ended = RelayRegistrationRequest {
            control: &control,
            device_id: &DeviceId::from("desk-1"),
            token: "assertion",
        }
        .await
        .expect_err("unentitled refusal");
        assert!(matches!(ended, SessionEnd::Unentitled));
        server_task.await.expect("server");

        let server_task = accept_once(server, CloseCode::AtCapacity);
        let control = client
            .connect(address, "localhost")
            .expect("dial")
            .await
            .expect("connect");
        let ended = RelayRegistrationRequest {
            control: &control,
            device_id: &DeviceId::from("desk-1"),
            token: "assertion",
        }
        .await
        .expect_err("capacity refusal");
        assert!(matches!(ended, SessionEnd::Unregistered(_)));
        server_task.await.expect("server");
    }
}
