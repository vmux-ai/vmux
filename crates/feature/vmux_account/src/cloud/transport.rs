use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_job::blocking::Lane;
use vmux_job::{BlockingCancellation, Job, JobPlugin};
use vmux_transport::framing::{Frame, FrameStream};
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

impl LocalCertificate {
    pub fn new(server: &Server, fingerprint: String) -> Result<Self, String> {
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
            authority: server.authority(),
            fingerprint,
        })
    }

    pub(crate) fn trust(&self, server: &Server) -> Result<Trust, String> {
        if self.authority != server.authority() {
            return Err("local Account certificate scope changed".into());
        }
        Ok(Trust::Desktop {
            fingerprint: self.fingerprint.clone(),
        })
    }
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
    pub(super) runtime: Arc<NativeRuntime>,
    endpoint: quinn::Endpoint,
    pub(super) connection: quinn::Connection,
    watch: tokio::task::JoinHandle<()>,
}

pub(super) struct NativeRuntime(Option<tokio::runtime::Runtime>);

impl std::ops::Deref for NativeRuntime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("owned Account runtime")
    }
}

impl Drop for NativeRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) server: Server,
    pub(super) wake: Option<Waker>,
    pub(super) trust: Trust,
    pub(super) local_only: bool,
}

impl Job for Open {
    type Output = Result<Transport, String>;

    fn run(self) -> Self::Output {
        let runtime = Arc::new(NativeRuntime(Some(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?,
        )));
        let opened = runtime.block_on(async {
            let canceled = Cancellation::wait();
            tokio::select! {
                _ = canceled => Err("account connection canceled".to_string()),
                result = tokio::time::timeout(Duration::from_secs(10), async {
                    let address = vmux_transport::quic::endpoint::resolve_preferring_ipv4(&self.server.host, self.server.port).await?;
                    if self.local_only && !address.ip().is_loopback() { return Err("local Account trust requires a loopback address".into()); }
                    let endpoint = self.trust.endpoint(address)?;
                    let connection = endpoint.connect(address, &self.server.host).map_err(|error| error.to_string())?.await.map_err(|error| error.to_string())?;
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
    pub(super) runtime: Arc<NativeRuntime>,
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
                    let (mut send, mut receive) = self.connection.open_bi().await.map_err(|error| error.to_string())?;
                    let frames = FrameStream::new(16 * 1024);
                    let frame = Frame::json(MessageType(0x0300), &self.request).map_err(|error| error.to_string())?;
                    if frame.body.len() > 16 * 1024 { return Err("account request exceeds frame limit".into()); }
                    frames.open(&mut send, &frame).await.map_err(|error| error.to_string())?;
                    send.finish().map_err(|error| error.to_string())?;
                    let frame = frames.accept(&mut receive).await.map_err(|error| format!("invalid account frame: {error:?}"))?;
                    let response: Response = frame.read_json(MessageType(0x0301)).map_err(|_| "invalid account response")?;
                    if !self.request.accepts(&response) { return Err("unexpected account response".into()); }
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
