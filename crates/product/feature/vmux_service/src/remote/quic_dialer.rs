use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::sync::watch;
use vmux_ecs::time::BackoffPolicy;
use vmux_transport::framing::{FrameStream, RoundTripError};
use vmux_transport::quic::endpoint::{QuicAddress, SelfSignedIdentity};
use vmux_transport::quic::tunnel::TunnelSocket;
use vmux_transport::quic::{Accepted, CloseCode, MessageType, RelaySetup};
use vmux_transport::{DeviceId, PeerRole};

use super::quic::RemoteState;
use crate::RemotePaths;
use crate::pairing::Relay;
use crate::storage::file::{PrivateFile, RemoteFs};
use crate::storage::pairing::RelayStorage;

pub(crate) struct RemoteDialer(pub(crate) RemoteState);

impl RemoteDialer {
    pub(crate) async fn dial(self, liveness: watch::Receiver<bool>) {
        Self::release_registration(&RemotePaths::current().relay_registration());
        let mut backoff = Backoff::new();
        loop {
            if !*liveness.borrow() {
                return;
            }
            let ended = Registration::hold(&self.0, &liveness).await;
            ended.report();
            if matches!(ended, SessionEnd::Unentitled) {
                self.0.sessions.mark_unentitled();
                return;
            }
            if !*liveness.borrow() {
                return;
            }
            tokio::select! {
                _ = tokio::time::sleep(backoff.after(&ended)) => {},
                _ = Self::stopped(liveness.clone()) => return,
            }
        }
    }

    pub(crate) async fn stopped(mut liveness: watch::Receiver<bool>) {
        while *liveness.borrow() {
            if liveness.changed().await.is_err() {
                return;
            }
        }
    }

    fn release_registration(path: &Path) {
        match RemoteFs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                %error,
                path = %path.display(),
                "remote quic: the relay registration could not be cleared"
            ),
        }
    }
}

struct Registration {
    control: quinn::Connection,
    _registered: RegisteredDevice,
    since: Instant,
}

impl Registration {
    const MIN_BUDGET: usize = 1200 + 64;

    async fn hold(state: &RemoteState, liveness: &watch::Receiver<bool>) -> SessionEnd {
        let identity = match IdentityStore::current().load_or_create() {
            Ok(identity) => identity,
            Err(error) => return SessionEnd::unregistered("desktop identity", error),
        };
        let opened = tokio::select! {
            result = Self::open(&state.device_id, &state.relay_token) => result,
            _ = RemoteDialer::stopped(liveness.clone()) => return SessionEnd::Unregistered("remote admission closed".into()),
        };
        match opened {
            Ok(registration) => registration.serve(state, &identity, liveness).await,
            Err(ended) => ended,
        }
    }

    async fn open(device_id: &DeviceId, token: &str) -> Result<Self, SessionEnd> {
        let relay = RelayStorage::configured();
        let control = RelayDialer(&relay).connect().await?;
        Self::register(&control, device_id, token).await?;
        let registered = RegisteredDevice::new(device_id)
            .map_err(|error| SessionEnd::unregistered("persist relay registration", error))?;
        tracing::info!(device_id = %device_id.as_str(), relay = %relay.url(), "remote quic: registered with the relay");
        Ok(Self {
            control,
            _registered: registered,
            since: Instant::now(),
        })
    }

    async fn serve(
        self,
        state: &RemoteState,
        identity: &SelfSignedIdentity,
        liveness: &watch::Receiver<bool>,
    ) -> SessionEnd {
        let socket = TunnelSocket::new(self.control.clone());
        let Some(budget) = socket.usable_mtu() else {
            return self.ended("the relay refused datagrams, so no packet can be tunnelled");
        };
        if budget < Self::MIN_BUDGET {
            return self.ended(format!(
                "the path to the relay carries {budget} bytes, below the {} a QUIC handshake needs",
                Self::MIN_BUDGET
            ));
        }
        let inner = match super::quic::InnerEndpoint::open(socket, identity) {
            Ok(inner) => inner,
            Err(error) => return self.ended(error),
        };
        let _registration = state.sessions.registration();
        inner
            .accept(state.clone(), liveness.clone(), self.control.clone())
            .await;
        let reason = format!(
            "control connection closed: {:?}",
            self.control.close_reason()
        );
        self.ended(reason)
    }

    fn ended(self, reason: impl Into<String>) -> SessionEnd {
        self.control
            .close(CloseCode::Normal.as_u32().into(), b"session-ended");
        SessionEnd::Registered {
            held: self.since.elapsed(),
            reason: reason.into(),
        }
    }

    async fn register(
        control: &quinn::Connection,
        device_id: &DeviceId,
        token: &str,
    ) -> Result<(), SessionEnd> {
        let setup = RelaySetup {
            device_id: device_id.clone(),
            role: PeerRole::Desktop,
            token: token.to_string(),
        };
        FrameStream::SETUP
            .round_trip_json::<_, Accepted>(
                control,
                MessageType::RELAY_SETUP,
                &setup,
                MessageType::RELAY_ACCEPTED,
            )
            .await
            .map_err(|error| match error {
                RoundTripError::OpenStream(error) => {
                    SessionEnd::unregistered("relay stream", error)
                }
                RoundTripError::Encode(error) => SessionEnd::unregistered("encode setup", error),
                RoundTripError::FrameTooLarge { .. } | RoundTripError::Write(_) => {
                    SessionEnd::unregistered("write setup", error)
                }
                RoundTripError::Finish(error) => SessionEnd::unregistered("finish", error),
                RoundTripError::Receive(error) => {
                    SessionEnd::from_refusal(control, format!("read acceptance: {error:?}"))
                }
            })?;
        Ok(())
    }
}

struct IdentityStore(RemotePaths);

impl IdentityStore {
    fn current() -> Self {
        Self(RemotePaths::current())
    }

    fn load_or_create(&self) -> std::io::Result<SelfSignedIdentity> {
        let cert_path = self.0.certificate();
        let key_path = self.0.key();
        if let (Ok(certificate_pem), Ok(private_key_pem)) = (
            RemoteFs::read_to_string(&cert_path),
            RemoteFs::read_to_string(&key_path),
        ) && !certificate_pem.trim().is_empty()
            && !private_key_pem.trim().is_empty()
        {
            let identity = SelfSignedIdentity::from_pem(certificate_pem, private_key_pem)
                .map_err(std::io::Error::other)?;
            self.persist_fingerprint(&identity.fingerprint)?;
            return Ok(identity);
        }
        let identity =
            SelfSignedIdentity::generate(Self::names()).map_err(std::io::Error::other)?;
        RemoteFs::write(&cert_path, &identity.certificate_pem)?;
        PrivateFile::new(key_path).write(&identity.private_key_pem)?;
        self.persist_fingerprint(&identity.fingerprint)?;
        Ok(identity)
    }

    fn persist_fingerprint(&self, fingerprint: &str) -> std::io::Result<()> {
        let path = self.0.fingerprint();
        if RemoteFs::read_to_string(&path).is_ok_and(|existing| existing.trim() == fingerprint) {
            return Ok(());
        }
        RemoteFs::write(&path, fingerprint)
    }

    fn names() -> Vec<String> {
        vec!["localhost".to_string(), "127.0.0.1".to_string()]
    }
}

struct RelayDialer<'a>(&'a Relay);

impl RelayDialer<'_> {
    async fn connect(&self) -> Result<quinn::Connection, SessionEnd> {
        let address = self.address().await.map_err(SessionEnd::Unregistered)?;
        let server_name = self.host().map_err(SessionEnd::Unregistered)?;
        let endpoint = vmux_transport::quic::endpoint::Trust::Relay
            .endpoint(address)
            .map_err(|error| SessionEnd::unregistered("relay client endpoint", error))?;
        let connecting = endpoint.connect(address, &server_name).map_err(|error| {
            SessionEnd::unregistered(format!("relay dial {} at {address}", self.0.url()), error)
        })?;
        connecting.await.map_err(|error| {
            SessionEnd::unregistered(
                format!("relay connect {} at {address}", self.0.url()),
                error,
            )
        })
    }

    async fn address(&self) -> Result<std::net::SocketAddr, String> {
        let parsed =
            url::Url::parse(self.0.url()).map_err(|error| format!("relay url: {error}"))?;
        let host = self.host()?;
        let port = parsed.port().unwrap_or(443);
        QuicAddress::resolve_preferring_ipv4(&host, port)
            .await
            .map_err(|e| e.to_string())
    }

    fn host(&self) -> Result<String, String> {
        let url = url::Url::parse(self.0.url()).map_err(|e| format!("relay url: {e}"))?;
        let raw = url.host_str().ok_or("relay url has no host")?;
        Ok(raw.trim_matches(['[', ']']).to_string())
    }
}

enum SessionEnd {
    Unentitled,
    Unregistered(String),
    Registered { held: Duration, reason: String },
}

impl SessionEnd {
    const STABLE: Duration = Duration::from_secs(60);

    fn unregistered(context: impl std::fmt::Display, error: impl std::fmt::Display) -> Self {
        Self::Unregistered(format!("{context}: {error}"))
    }

    fn from_refusal(control: &quinn::Connection, fallback: String) -> Self {
        if let Some(quinn::ConnectionError::ApplicationClosed(frame)) = control.close_reason()
            && u32::try_from(frame.error_code.into_inner())
                .ok()
                .and_then(CloseCode::from_u32)
                == Some(CloseCode::Unentitled)
        {
            return Self::Unentitled;
        }
        Self::Unregistered(fallback)
    }

    fn proves_the_relay_is_up(&self) -> bool {
        match self {
            Self::Unentitled | Self::Unregistered(_) => false,
            Self::Registered { held, .. } => *held >= Self::STABLE,
        }
    }

    fn report(&self) {
        match self {
            Self::Unentitled => {
                tracing::warn!(
                    "remote quic: relay refused registration because the account is not entitled"
                );
            }
            Self::Unregistered(reason) => {
                tracing::warn!(reason = %reason, "remote quic: could not register with the relay");
            }
            Self::Registered { held, reason } => tracing::warn!(
                held_secs = held.as_secs(),
                reason = %reason,
                "remote quic: relay session ended"
            ),
        }
    }
}

struct Backoff {
    policy: BackoffPolicy,
    attempts: u32,
}

impl Backoff {
    const POLICY: BackoffPolicy =
        BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(30));

    fn new() -> Self {
        Self {
            policy: Self::POLICY,
            attempts: 0,
        }
    }

    fn after(&mut self, ended: &SessionEnd) -> Duration {
        if ended.proves_the_relay_is_up() {
            self.policy.reset(&mut self.attempts);
        }
        self.policy
            .next_delay(&mut self.attempts)
            .unwrap_or(self.policy.max)
    }
}

struct RegisteredDevice {
    path: PathBuf,
}

impl RegisteredDevice {
    fn new(device_id: &DeviceId) -> std::io::Result<Self> {
        let path = RemotePaths::current().relay_registration();
        PrivateFile::new(&path).write(device_id.as_str())?;
        Ok(Self { path })
    }
}

impl Drop for RegisteredDevice {
    fn drop(&mut self) {
        RemoteDialer::release_registration(&self.path);
    }
}

#[cfg(test)]
mod tests {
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
            let mut backoff = Self::new();
            let mut seconds = Vec::new();
            for _ in 0..rounds {
                seconds.push(backoff.after(&ended()).as_secs());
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
        let mut backoff = Backoff::new();
        for _ in 0..6 {
            backoff.after(&SessionEnd::never_connected());
        }

        assert_eq!(
            backoff.after(&SessionEnd::held_for(Duration::from_secs(12 * 60))),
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
            std::fs::write(path, "device-1").expect("write registration");
            Self {
                path: path.to_path_buf(),
            }
        }
    }

    #[test]
    fn the_recorded_registration_does_not_outlive_its_session() {
        let directory = vmux_test::TestTempDir::new("vmux-svc-dialer-reg").expect("temp dir");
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
        let directory = vmux_test::TestTempDir::new("vmux-svc-dialer-abort").expect("temp dir");
        let path = directory.join("remote-relay-registration");

        let claimed = path.clone();
        let (holding, held) = tokio::sync::oneshot::channel();
        let dialer = tokio::spawn(async move {
            let _registered = RegisteredDevice::recorded_at(&claimed);
            let _ = holding.send(());
            std::future::pending::<()>().await;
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
        let identity = SelfSignedIdentity::generate(vec!["localhost".into()]).expect("self-signed");
        let server = identity
            .listen((std::net::Ipv4Addr::LOCALHOST, 0).into())
            .expect("listen");
        let address = server.local_addr().expect("local addr");
        let fingerprint = identity.fingerprint.clone();

        let accept_once = |server: quinn::Endpoint, code: CloseCode| {
            tokio::spawn(async move {
                let incoming = server.accept().await.expect("incoming");
                let connection = incoming.await.expect("connect");
                let (_send, mut recv) = connection.accept_bi().await.expect("bi");
                let _ = FrameStream::SETUP.accept(&mut recv).await;
                connection.close(code.as_u32().into(), b"refused");
                server.wait_idle().await;
            })
        };

        let server_task = accept_once(server.clone(), CloseCode::Unentitled);
        let client = vmux_transport::quic::endpoint::Trust::Desktop {
            fingerprint: fingerprint.clone(),
        }
        .endpoint(address)
        .expect("client");
        let control = client
            .connect(address, "localhost")
            .expect("dial")
            .await
            .expect("connect");
        let ended = Registration::register(&control, &DeviceId::new("desk-1"), "assertion")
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
        let ended = Registration::register(&control, &DeviceId::new("desk-1"), "assertion")
            .await
            .expect_err("capacity refusal");
        assert!(matches!(ended, SessionEnd::Unregistered(_)));
        server_task.await.expect("server");
    }
}
