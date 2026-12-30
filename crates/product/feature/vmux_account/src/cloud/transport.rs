use std::net::IpAddr;
use std::sync::Arc;
use std::task::Waker;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, JobWake, Lane,
};
use vmux_transport::SingleWorkerRuntime;
use vmux_transport::framing::{FrameStream, RoundTripError};
use vmux_transport::quic::MessageType;
use vmux_transport::quic::endpoint::{QuicAddress, Trust};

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
    pub(super) authority: String,
    pub(super) fingerprint: String,
}

impl LocalCertificate {
    pub fn new(server: &Server, fingerprint: String) -> Result<Self, String> {
        let local = server.host == "localhost"
            || server
                .host
                .parse::<IpAddr>()
                .is_ok_and(|host| host.is_loopback());
        if !local
            || !(matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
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

#[derive(Message)]
pub(crate) struct CloseRequest {
    pub entity: Entity,
}

impl bevy_app::Plugin for TransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<OpenOutcome>::default(),
            BlockingTaskPlugin::<RoundTripOutcome>::default(),
            DeadlinePlugin::<PollDelay>::default(),
            dispatch::DispatchPlugin,
            apply::ApplyPlugin,
        ))
        .add_message::<CloseRequest>()
        .add_systems(
            Update,
            (submit_open, submit_round_trip).in_set(JobSet::Submit),
        );
    }
}

#[derive(Component)]
pub(super) struct Transport {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    endpoint: quinn::Endpoint,
    pub(super) connection: quinn::Connection,
    watch: JoinHandle<()>,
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

#[derive(Component)]
pub(super) struct OpenOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct OpenOutcome(pub(super) Option<Result<Transport, String>>);

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct RoundTrip {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    pub(super) connection: quinn::Connection,
    pub(super) request: Request,
}

#[derive(Component)]
pub(super) struct RoundTripOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct RoundTripOutcome(pub(super) Option<Result<Response, String>>);

fn submit_open(
    pending: Populated<
        (Entity, &Open, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<BlockingTaskRunning<OpenOutcome>>),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Open>();
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Long, move |cancel: CancelToken| {
            let result = (|| -> Result<Transport, String> {
                let runtime =
                    Arc::new(SingleWorkerRuntime::new().map_err(|error| error.to_string())?);
                let opened = runtime.block_on(async {
                    let canceled = Cancellation(&cancel).wait();
                    tokio::select! {
                        _ = canceled => Err("account connection canceled".to_string()),
                        result = timeout(Duration::from_secs(10), async {
                            let address = QuicAddress::resolve_preferring_ipv4(&job.host, job.port).await.map_err(|error| error.to_string())?;
                            if job.local_only && !address.ip().is_loopback() { return Err("local Account trust requires a loopback address".into()); }
                            let endpoint = job.trust.endpoint(address).map_err(|error| error.to_string())?;
                            let connection = endpoint.connect(address, &job.host).map_err(|error| error.to_string())?.await.map_err(|error| error.to_string())?;
                            Ok::<_, String>((endpoint, connection))
                        }) => result.map_err(|_| "account connection timed out".to_string())?,
                    }
                })?;
                let (endpoint, connection) = opened;
                let watched = connection.clone();
                let watch = runtime.spawn(async move {
                    watched.closed().await;
                    if let Some(wake) = job.wake {
                        wake.wake();
                    }
                });
                Ok(Transport {
                    runtime,
                    endpoint,
                    connection,
                    watch,
                })
            })();
            OpenOutcome(Some(result))
        })).0 {
            commands
                .entity(entity)
                .try_remove::<Open>()
                .try_insert((
                    OperationState::Running,
                    OpenOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

fn submit_round_trip(
    pending: Populated<
        (Entity, &RoundTrip, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<RoundTripOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<RoundTrip>();
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = job.runtime.block_on(async {
                    let canceled = Cancellation(&cancel).wait();
                    tokio::select! {
                        _ = canceled => Err("account request canceled".to_string()),
                        result = timeout(Duration::from_secs(10), async {
                            let response: Response = FrameStream::SETUP
                                .round_trip_json(
                                    &job.connection,
                                    MessageType::ACCOUNT_REQUEST,
                                    &job.request,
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
                            if !job.request.accepts(&response) {
                                return Err("unexpected account response".into());
                            }
                            Ok(response)
                        }) => result.map_err(|_| "account request timed out".to_string())?,
                    }
                });
                RoundTripOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<RoundTrip>()
                .try_insert((
                    OperationState::Running,
                    RoundTripOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

struct Cancellation<'a>(&'a CancelToken);

impl Cancellation<'_> {
    async fn wait(self) {
        loop {
            if self.0.is_canceled() {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
    }
}

pub(super) struct PollDelay;

#[derive(Component)]
pub(crate) struct Reply(pub(crate) Option<Result<Response, String>>);
