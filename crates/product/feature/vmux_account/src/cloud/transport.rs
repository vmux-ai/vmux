use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_job::blocking::Lane;
use vmux_job::{BlockingCancellation, Job, JobPlugin};
use vmux_transport::SingleWorkerRuntime;
use vmux_transport::framing::{FrameStream, RoundTripError};
use vmux_transport::quic::MessageType;
use vmux_transport::quic::endpoint::Trust;

use crate::Server;
use crate::wire::{Request, Response};

mod apply;
mod dispatch;

pub(crate) struct TransportPlugin;

#[derive(Component, Default)]
pub(crate) struct NativePeer;

#[derive(Component, Clone, PartialEq, Eq)]
#[component(immutable)]
pub struct LocalCertificate {
    authority: String,
    fingerprint: String,
}

impl TryFrom<(&Server, String)> for LocalCertificate {
    type Error = String;

    fn try_from((server, fingerprint): (&Server, String)) -> Result<Self, Self::Error> {
        let local = server.host == "localhost"
            || server
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|host| host.is_loopback());
        if !local
            || !(matches!(vmux_profile::build_profile(), "dev" | "local")
                || vmux_profile::SessionEnvironment::is_test())
            || fingerprint.len() != 64
            || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(
                "local Account trust requires an explicit development/test loopback certificate"
                    .into(),
            );
        }
        Ok(Self {
            authority: server.to_string(),
            fingerprint,
        })
    }
}

pub(crate) fn local_certificate_trust(
    certificate: &LocalCertificate,
    server: &Server,
) -> Result<Trust, String> {
    if certificate.authority != server.to_string() {
        return Err("local Account certificate scope changed".into());
    }
    Ok(Trust::Desktop {
        fingerprint: certificate.fingerprint.clone(),
    })
}

#[derive(Message)]
pub(crate) struct CloseRequest {
    pub entity: Entity,
}

impl bevy_app::Plugin for TransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<Open>::default(),
            JobPlugin::<RoundTrip>::default(),
            JobPlugin::<Delay>::default(),
            dispatch::DispatchPlugin,
            apply::ApplyPlugin,
        ))
        .add_message::<CloseRequest>();
    }
}

#[derive(Component)]
pub(super) struct Transport {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    endpoint: quinn::Endpoint,
    pub(super) connection: quinn::Connection,
    watch: tokio::task::JoinHandle<()>,
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.watch.abort();
        self.connection
            .close(0u32.into(), b"account connection closed");
        self.endpoint
            .close(0u32.into(), b"account connection closed");
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Open {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) wake: Option<Waker>,
    pub(super) trust: Trust,
    pub(super) local_only: bool,
}

impl Job for Open {
    type Output = Result<Transport, String>;

    fn run(self) -> Self::Output {
        let runtime = Arc::new(SingleWorkerRuntime::new().map_err(|error| error.to_string())?);
        let opened = runtime.block_on(async {
            let canceled = Cancellation::wait();
            tokio::select! {
                _ = canceled => Err("account connection canceled".to_string()),
                result = tokio::time::timeout(Duration::from_secs(10), async {
                    let address = vmux_transport::quic::endpoint::resolve_preferring_ipv4(&self.host, self.port).await?;
                    if self.local_only && !address.ip().is_loopback() { return Err("local Account trust requires a loopback address".into()); }
                    let endpoint = self.trust.endpoint(address)?;
                    let connection = endpoint.connect(address, &self.host).map_err(|error| error.to_string())?.await.map_err(|error| error.to_string())?;
                    Ok::<_, String>((endpoint, connection))
                }) => result.map_err(|_| "account connection timed out".to_string())?,
            }
        })?;
        let (endpoint, connection) = opened;
        let watched = connection.clone();
        let watch = runtime.spawn(async move {
            watched.closed().await;
            if let Some(wake) = self.wake {
                wake.wake();
            }
        });
        Ok(Transport {
            runtime,
            endpoint,
            connection,
            watch,
        })
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct RoundTrip {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    pub(super) connection: quinn::Connection,
    pub(super) request: Request,
}

impl Job for RoundTrip {
    type Output = Result<Response, String>;

    fn run(self) -> Self::Output {
        self.runtime.block_on(async {
            let canceled = Cancellation::wait();
            tokio::select! {
                _ = canceled => Err("account request canceled".to_string()),
                result = tokio::time::timeout(Duration::from_secs(10), async {
                    let response: Response = FrameStream::SETUP
                        .round_trip_json(
                            &self.connection,
                            MessageType::ACCOUNT_REQUEST,
                            &self.request,
                            MessageType::ACCOUNT_RESPONSE,
                        )
                        .await
                        .map_err(|error| match error {
                            RoundTripError::FrameTooLarge { .. } => {
                                "account request exceeds frame limit".to_string()
                            }
                            RoundTripError::Receive(inner) => {
                                format!("invalid account frame: {inner:?}")
                            }
                            other => other.to_string(),
                        })?;
                    if !self.request.accepts(&response) {
                        return Err("unexpected account response".into());
                    }
                    Ok(response)
                }) => result.map_err(|_| "account request timed out".to_string())?,
            }
        })
    }
}

struct Cancellation;

impl Cancellation {
    async fn wait() {
        loop {
            if BlockingCancellation::canceled() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Delay(pub(super) u64);

impl Job for Delay {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        let end = Instant::now() + Duration::from_secs(self.0.min(60));
        while Instant::now() < end {
            if BlockingCancellation::canceled() {
                return Err("account polling canceled".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn lane(&self) -> Lane {
        Lane::Long
    }
}

#[derive(Component)]
pub(crate) struct Reply(pub(crate) Option<Result<Response, String>>);
